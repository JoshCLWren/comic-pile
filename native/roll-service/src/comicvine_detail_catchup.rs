//! Finite ComicVine detail catch-up on the existing daily release-sync cron.
//!
//! Issues enter the library through imports and the daily release append, and
//! those paths fetch deep ComicVine metadata in the same request. A fetch can
//! still fail (provider down, throttled, credential absent) or an older
//! roster-only row can predate the import-time fetch. This pass is the backfill
//! for exactly those rows: at most [`MAX_ISSUES_PER_RUN`] confirmed issues per
//! daily run, least recently considered first, stopping at the first throttle.
//! Opening an issue never calls the provider; it reads whatever is stored.

#![forbid(unsafe_code)]

use crate::comicvine_provider::{self, MetadataHydrationOutcome};
use crate::{db, ApiError, AppState};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// At most this many provider calls per daily run. ComicVine's documented free
/// allowance is 200 requests/hour; one daily batch stays far below it, and the
/// pass also stops at the first 429 so a throttle is never hammered.
pub(crate) const MAX_ISSUES_PER_RUN: i64 = 25;
/// One issue's provider call must not consume the whole release-sync budget.
const PER_ISSUE_BUDGET: Duration = Duration::from_secs(8);

/// Outcome of one bounded pass. Internal only: the release-sync wire contract
/// does not change; the counts are logged.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CatchupReport {
    pub checked: usize,
    pub filled: usize,
    pub failed: usize,
    /// Guard-refused saves. Correct and final while the guarding condition
    /// holds; recorded separately from failures so the nightly log shows them
    /// as skipped, not failed.
    pub skipped: usize,
    pub rate_limited: bool,
}

/// Confirmed issue identities with no deep ComicVine metadata yet, least
/// recently considered first. `updated_at` is the rotation cursor: a failed
/// attempt touches it so one permanently broken identity cannot starve the
/// rest. A guard refusal defers the identity by moving the cursor into the
/// future; future-dated rows are excluded here so a refused row is not
/// retried nightly until the deferral elapses. `DISTINCT ON` keeps one
/// identity per issue even if several mappings are confirmed; the second
/// DISTINCT ON keeps a shared identity from consuming several batch slots or
/// being fetched again in the same pass after a save or refusal.
// metadata-json-archive-read: the catch-up queue selects identities whose raw-payload deep fetch is incomplete or stale; those fields exist only in the archive
const CANDIDATE_SQL: &str = "SELECT user_id, issue_id, identity_id, external_id FROM (\
     SELECT DISTINCT ON (identity_id) user_id, issue_id, identity_id, external_id, updated_at FROM (\
     SELECT DISTINCT ON (i.id) t.user_id, i.id AS issue_id, e.id AS identity_id, \
            e.external_id, e.updated_at \
     FROM external_identities e \
     JOIN issue_external_identity_mappings m \
       ON m.external_identity_id = e.id AND m.status = 'confirmed' \
     JOIN issues i ON i.id = m.issue_id AND i.merged_into_issue_id IS NULL \
     JOIN threads t ON t.id = i.thread_id \
     WHERE e.provider = 'comicvine' AND e.entity_type = 'issue' \
       AND (e.metadata_json->>'deep_metadata_refreshed_at' IS NULL \
            OR e.metadata_json->'raw_provider_payload' IS NULL) \
       AND (e.updated_at IS NULL OR e.updated_at <= now()) \
     ORDER BY i.id, e.id\
     ) per_issue \
     ORDER BY identity_id, issue_id\
 ) candidates \
 ORDER BY updated_at ASC NULLS FIRST, identity_id \
 LIMIT $1";

/// One bounded catch-up pass across every reader's stored issues.
pub(crate) async fn run(
    state: &Arc<AppState>,
    api_key: Option<&str>,
    deadline: Option<Instant>,
) -> Result<CatchupReport, ApiError> {
    let mut report = CatchupReport::default();
    let Some(api_key) = api_key.filter(|key| !key.trim().is_empty()) else {
        return Ok(report);
    };
    let connection = db::checkout(state).await?;
    let rows = connection
        .query(CANDIDATE_SQL, &[&MAX_ISSUES_PER_RUN])
        .await
        .map_err(db::query_error)?;
    drop(connection);

    for row in rows {
        let remaining = deadline.map(|limit| limit.saturating_duration_since(Instant::now()));
        if remaining.is_some_and(|left| left.is_zero()) {
            break;
        }
        let budget = remaining.map_or(PER_ISSUE_BUDGET, |left| left.min(PER_ISSUE_BUDGET));
        let user_id: i32 = row.get(0);
        let issue_id: i32 = row.get(1);
        let identity_id: i32 = row.get(2);
        let external_id: String = row.get(3);
        report.checked += 1;
        let hydration = comicvine_provider::hydrate_confirmed_identity_inline_for(
            state,
            user_id,
            issue_id,
            Some(&external_id),
            budget,
            api_key,
            false,
        )
        .await;
        match hydration.outcome {
            MetadataHydrationOutcome::Complete | MetadataHydrationOutcome::NoCredits => {
                report.filled += 1;
            }
            MetadataHydrationOutcome::RateLimited => {
                report.rate_limited = true;
                break;
            }
            MetadataHydrationOutcome::ProviderNotConfigured => break,
            _ => {
                if hydration.outcome == MetadataHydrationOutcome::PersistFailed && hydration.refused
                {
                    // A guard-refused save is correct and final for as long as
                    // the guarding condition holds. Record it as a skip and defer
                    // the identity out of the candidate rotation instead of
                    // touching it back for a nightly retry.
                    report.skipped += 1;
                    defer_refused(state, identity_id).await;
                } else {
                    report.failed += 1;
                    touch_considered(state, identity_id).await;
                }
            }
        }
    }
    Ok(report)
}

/// Fetch details for issues an append just added to a library: one provider
/// call per new issue, bounded by the run deadline. A failure is logged by the
/// caller and never undoes the committed append; the daily catch-up retries it.
pub(crate) async fn hydrate_adopted(
    state: &Arc<AppState>,
    user_id: i32,
    issues: &[(i32, String)],
    api_key: &str,
    deadline: Option<Instant>,
) -> CatchupReport {
    let mut report = CatchupReport::default();
    if api_key.trim().is_empty() {
        return report;
    }
    for (issue_id, external_id) in issues {
        let remaining = deadline.map(|limit| limit.saturating_duration_since(Instant::now()));
        if remaining.is_some_and(|left| left.is_zero()) {
            break;
        }
        let budget = remaining.map_or(PER_ISSUE_BUDGET, |left| left.min(PER_ISSUE_BUDGET));
        report.checked += 1;
        let hydration = comicvine_provider::hydrate_confirmed_identity_inline_for(
            state,
            user_id,
            *issue_id,
            Some(external_id),
            budget,
            api_key,
            false,
        )
        .await;
        match hydration.outcome {
            MetadataHydrationOutcome::Complete | MetadataHydrationOutcome::NoCredits => {
                report.filled += 1;
            }
            MetadataHydrationOutcome::RateLimited => {
                report.rate_limited = true;
                break;
            }
            MetadataHydrationOutcome::ProviderNotConfigured => break,
            _ => report.failed += 1,
        }
    }
    report
}

/// Defer a guard-refused identity out of the candidate rotation for 30 days.
/// The candidate query excludes future-dated rows, so a refused save is not
/// retried nightly until the guarding condition has had time to change.
async fn defer_refused(state: &Arc<AppState>, identity_id: i32) {
    // A failed deferral leaves the identity in tomorrow's rotation, so it is
    // logged where an operator sees it (#8012), never swallowed.
    let connection = match db::checkout(state).await {
        Ok(connection) => connection,
        Err(error) => {
            tracing::warn!(
                identity_id,
                error_kind = crate::error_kind(&error),
                "catch-up could not defer a refused identity"
            );
            return;
        }
    };
    if let Err(error) = connection
        .execute(
            "UPDATE external_identities SET updated_at = now() + interval '30 days' WHERE id = $1",
            &[&identity_id],
        )
        .await
    {
        tracing::warn!(
            identity_id,
            sqlstate = error.as_db_error().map_or("none", |e| e.code().code()),
            "catch-up could not defer a refused identity"
        );
    }
}

/// Move a failed identity to the back of the rotation without claiming any
/// provider result. `updated_at` is already the row's last-considered clock.
async fn touch_considered(state: &Arc<AppState>, identity_id: i32) {
    let Ok(connection) = db::checkout(state).await else {
        return;
    };
    if let Err(error) = connection
        .execute(
            "UPDATE external_identities SET updated_at = now() WHERE id = $1",
            &[&identity_id],
        )
        .await
    {
        tracing::debug!(
            error_kind = crate::error_kind(&error),
            "catch-up rotation touch failed"
        );
    }
}

#[cfg(test)]
mod tests;
