//! Bounded Metron issue-fact backfill for the existing library (#7807).
//!
//! Fills Metron publishing facts for confirmed ComicVine issue identities in
//! small batches. A run stops and resumes without repeating finished comics by
//! persisting per-identity match state (`matched` or `none`). The caller keeps
//! part of Metron's daily budget free by passing `max_requests`; the run also
//! stops on the provider's rate-limit signal.

#![forbid(unsafe_code)]

use crate::{db, metron_provider, ApiError, AppState};
use std::{sync::Arc, time::Instant};

mod sql;

pub(crate) const DEFAULT_MAX_IDENTITIES_PER_RUN: i64 = 100;
/// Conservative request budget: two Metron calls per matched issue (lookup +
/// detail), one per miss. Leaves room for series status checks and new comics.
pub(crate) const DEFAULT_MAX_REQUESTS: usize = 200;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BackfillReport {
    pub checked: usize,
    pub filled: usize,
    pub missing: usize,
    pub failed: usize,
    pub rate_limited: bool,
    pub requests_made: usize,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct BackfillBudget {
    pub max_identities: i64,
    pub max_requests: usize,
}

impl Default for BackfillBudget {
    fn default() -> Self {
        Self {
            max_identities: DEFAULT_MAX_IDENTITIES_PER_RUN,
            max_requests: DEFAULT_MAX_REQUESTS,
        }
    }
}

/// Scheduled release-sync phase: run a bounded backfill and log the outcome.
pub(crate) async fn run_scheduled_phase(state: &Arc<AppState>, deadline: Option<Instant>) {
    let metron_backfill_key = metron_provider::api_key();
    match run(
        state,
        metron_backfill_key.as_deref(),
        BackfillBudget::default(),
        deadline,
    )
    .await
    {
        Ok(backfill) => tracing::info!(
            checked = backfill.checked,
            filled = backfill.filled,
            missing = backfill.missing,
            failed = backfill.failed,
            rate_limited = backfill.rate_limited,
            requests_made = backfill.requests_made,
            "metron issue fact backfill"
        ),
        Err(error) => tracing::warn!(error = %error.detail(), "metron issue fact backfill failed"),
    }
}


fn comicvine_issue_id(external_id: &str) -> Option<u32> {
    external_id
        .trim()
        .strip_prefix("4000-")
        .unwrap_or(external_id.trim())
        .parse::<u32>()
        .ok()
        .filter(|id| *id > 0)
}

/// Run one bounded Metron issue-fact backfill pass.
pub(crate) async fn run(
    state: &Arc<AppState>,
    api_key: Option<&str>,
    budget: BackfillBudget,
    deadline: Option<Instant>,
) -> Result<BackfillReport, ApiError> {
    let mut report = BackfillReport::default();
    let Some(api_key) = api_key
        .map(str::trim)
        .filter(|key| !key.is_empty() && !key.chars().any(char::is_control))
    else {
        return Ok(report);
    };

    let connection = db::checkout(state).await?;
    let rows = connection
        .query(sql::CANDIDATES_SQL, &[&budget.max_identities])
        .await
        .map_err(db::query_error)?;
    drop(connection);

    for row in rows {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            break;
        }
        if report.requests_made >= budget.max_requests {
            break;
        }

        let identity_id: i32 = row.get(0);
        let external_id: String = row.get(1);
        report.checked += 1;

        let Some(cv_id) = comicvine_issue_id(&external_id) else {
            // Not a ComicVine numeric id; record as missing so it is not retried.
            persist_none(state, identity_id).await?;
            report.missing += 1;
            continue;
        };

        // Request 1: lookup Metron issue id by ComicVine id.
        report.requests_made += 1;
        let metron_id =
            match metron_provider::lookup_issue_id_by_comicvine_id(&state.outbound, api_key, cv_id)
                .await
            {
                Ok(Some(id)) => id,
                Ok(None) => {
                    match persist_none(state, identity_id).await {
                        Ok(()) => report.missing += 1,
                        Err(error) => {
                            tracing::warn!(
                                identity_id,
                                error_kind = crate::error_kind(&error),
                                "metron issue backfill miss persist failed"
                            );
                            report.failed += 1;
                        }
                    }
                    continue;
                }
                Err(metron_provider::MetronFailure::RateLimited { retry_after_seconds }) => {
                    tracing::info!(
                        identity_id,
                        retry_after_seconds,
                        "metron issue backfill paused by rate limit"
                    );
                    report.rate_limited = true;
                    break;
                }
                Err(metron_provider::MetronFailure::NotConfigured) => break,
                Err(failure) => {
                    tracing::warn!(identity_id, ?failure, "metron issue backfill lookup failed");
                    report.failed += 1;
                    continue;
                }
            };

        // Request 2: fetch detail. Respect remaining budget.
        if report.requests_made >= budget.max_requests {
            // Don't leave this identity half-finished; it will be retried.
            break;
        }
        report.requests_made += 1;
        let facts = match metron_provider::get_issue_facts(&state.outbound, api_key, metron_id).await
        {
            Ok(facts) => facts,
            Err(metron_provider::MetronFailure::RateLimited { retry_after_seconds }) => {
                tracing::info!(
                    identity_id,
                    retry_after_seconds,
                    "metron issue backfill paused by rate limit"
                );
                report.rate_limited = true;
                break;
            }
            Err(metron_provider::MetronFailure::NotConfigured) => break,
            Err(failure) => {
                tracing::warn!(identity_id, ?failure, "metron issue backfill detail failed");
                report.failed += 1;
                continue;
            }
        };

        match persist_matched(state, identity_id, &facts).await {
            Ok(()) => report.filled += 1,
            Err(error) => {
                tracing::warn!(
                    identity_id,
                    error_kind = crate::error_kind(&error),
                    "metron issue backfill persist failed"
                );
                report.failed += 1;
            }
        }
    }

    Ok(report)
}

async fn persist_matched(
    state: &Arc<AppState>,
    identity_id: i32,
    facts: &metron_provider::MetronIssueFacts,
) -> Result<(), ApiError> {
    let mut connection = db::checkout(state).await?;
    let transaction = connection
        .transaction()
        .await
        .map_err(db::query_error)?;
    let fact_params: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[
        &identity_id,
        &facts.metron_issue_id,
        &facts.price,
        &facts.page_count,
        &facts.upc,
        &facts.sku,
        &facts.order_cutoff_date,
        &facts.store_date,
        &facts.gcd_issue_key,
    ];
    transaction
        .execute(sql::UPSERT_MATCHED_FACT_SQL, fact_params)
        .await
        .map_err(db::query_error)?;
    transaction
        .execute(sql::DELETE_VARIANTS_SQL, &[&identity_id])
        .await
        .map_err(db::query_error)?;
    for variant_id in &facts.variant_metron_issue_ids {
        let params: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&identity_id, variant_id];
        transaction
            .execute(sql::INSERT_VARIANT_SQL, params)
            .await
            .map_err(db::query_error)?;
    }
    transaction
        .execute(sql::DELETE_REPRINTS_SQL, &[&identity_id])
        .await
        .map_err(db::query_error)?;
    for reprint_id in &facts.reprint_metron_issue_ids {
        let params: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&identity_id, reprint_id];
        transaction
            .execute(sql::INSERT_REPRINT_SQL, params)
            .await
            .map_err(db::query_error)?;
    }
    let matched_state: &str = "matched";
    let metron_key: Option<i64> = Some(facts.metron_issue_id);
    let state_params: &[&(dyn tokio_postgres::types::ToSql + Sync)] =
        &[&identity_id, &matched_state, &metron_key];
    transaction
        .execute(sql::UPSERT_STATE_SQL, state_params)
        .await
        .map_err(db::query_error)?;
    transaction
        .commit()
        .await
        .map_err(db::query_error)?;
    Ok(())
}

async fn persist_none(state: &Arc<AppState>, identity_id: i32) -> Result<(), ApiError> {
    let connection = db::checkout(state).await?;
    let no_key: Option<i64> = None;
    let none_state: &str = "none";
    let params: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&identity_id, &none_state, &no_key];
    connection
        .execute(sql::UPSERT_STATE_SQL, params)
        .await
        .map_err(db::query_error)?;
    Ok(())
}

#[cfg(test)]
mod tests;
