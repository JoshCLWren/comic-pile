//! One bounded publication refresh pass (#7404).
//!
//! The scheduling unit is a confirmed ComicVine volume, not a thread mapping.
//! Each selected volume gets one release history and one provider lookup, and
//! the result fans out to every eligible thread that maps it.

use super::{
    parse_day, release_days, release_gap, sql, volume_id, PublicationWrite,
    RefreshReport, ReleaseGap, MAX_SERIES_PER_REFRESH, NO_MATCH_RECHECK_DAYS,
    SOLICITATION_HORIZON_DAYS,
};
use crate::{db, metron_provider, ApiError, AppState};
use chrono::{NaiveDate, Utc};
use std::{sync::Arc, time::Instant};

/// One eligible thread mapping of a selected volume and its persisted state.
struct Mapping {
    thread_id: i32,
    identity_id: i32,
    match_state: Option<String>,
    series_id: Option<i64>,
    modified: Option<String>,
    /// A persisted no-match still inside its weekly retry window.
    waiting: bool,
}

impl Mapping {
    fn matched(&self) -> bool {
        self.match_state.as_deref() == Some("matched")
    }
}

struct Volume {
    slot: i64,
    external_id: String,
    fallback: ReleaseGap,
    mappings: Vec<Mapping>,
}

/// Rows to write, and rows that were considered but keep their stored values.
#[derive(Default)]
struct Pending {
    writes: Vec<(i32, i32, PublicationWrite)>,
    /// Considered rows that persist no provider change still advance the
    /// rotation cursor, so the next bounded batch starts after them.
    touches: Vec<(i32, i32)>,
}

impl Pending {
    fn touch(&mut self, mapping: &Mapping) {
        self.touches.push((mapping.thread_id, mapping.identity_id));
    }

    fn write(&mut self, mapping: &Mapping, write: PublicationWrite) {
        self.writes
            .push((mapping.thread_id, mapping.identity_id, write));
    }

    /// Store a fallback-only state, except over a known provider match: a
    /// missing or failed answer is not evidence that it changed. Returns
    /// whether any row is written.
    fn fallback<'a>(
        &mut self,
        mappings: impl IntoIterator<Item = &'a Mapping>,
        match_state: &'static str,
        fallback: ReleaseGap,
    ) -> bool {
        let mut wrote = false;
        for mapping in mappings {
            if mapping.matched() {
                self.touch(mapping);
            } else {
                self.write(mapping, PublicationWrite::fallback_only(match_state, fallback));
                wrote = true;
            }
        }
        wrote
    }
}

/// Refresh and log one pass. `user_id` limits it to one reader's volumes;
/// `None` is the scheduled pass across every reader. Failures never fail the
/// release sync it rides on: a later run retries.
pub(crate) async fn refresh_and_log(
    state: &Arc<AppState>,
    user_id: Option<i32>,
    deadline: Option<Instant>,
) {
    let api_key = metron_provider::api_key();
    let today = Utc::now().date_naive();
    // Only a reader's own request names a reader, and it may also re-evaluate
    // volumes the scheduled pass skips.
    let manual = user_id.is_some();
    match refresh_at(state, user_id, api_key.as_deref(), today, deadline, manual).await {
        Ok(report) => tracing::info!(
            user_id,
            checked = report.checked,
            matched = report.matched,
            missing = report.missing,
            unavailable = report.unavailable,
            skipped = report.skipped,
            failed = report.failed,
            rate_limited = report.rate_limited,
            "series publication refresh"
        ),
        Err(error) => {
            tracing::warn!(user_id, error = %error.detail(), "series publication refresh failed")
        }
    }
}

/// Injectable clock and credential so tests never mutate process environment
/// state or depend on the wall clock.
#[cfg(test)]
pub(super) async fn refresh_for_user_at(
    state: &Arc<AppState>,
    user_id: i32,
    api_key: Option<&str>,
    today: NaiveDate,
    deadline: Option<Instant>,
    manual: bool,
) -> Result<RefreshReport, ApiError> {
    refresh_at(state, Some(user_id), api_key, today, deadline, manual).await
}

#[cfg(test)]
pub(super) async fn refresh_all_at(
    state: &Arc<AppState>,
    api_key: Option<&str>,
    today: NaiveDate,
) -> Result<RefreshReport, ApiError> {
    refresh_at(state, None, api_key, today, None, false).await
}

async fn select_volumes(
    state: &Arc<AppState>,
    user_id: Option<i32>,
    today: NaiveDate,
    manual: bool,
) -> Result<Vec<Volume>, ApiError> {
    let inactive_after = state.publication_policy.inactive_after_days;
    let connection = db::checkout(state).await?;
    connection
        .execute(sql::AGE_SQL, &[&user_id, &today, &inactive_after])
        .await
        .map_err(db::query_error)?;
    let rows = connection
        .query(
            sql::SERIES_SQL,
            &[
                &user_id,
                &MAX_SERIES_PER_REFRESH,
                &today,
                &manual,
                &inactive_after,
                &NO_MATCH_RECHECK_DAYS,
            ],
        )
        .await
        .map_err(db::query_error)?;

    let mut volumes: Vec<Volume> = Vec::new();
    for row in rows {
        let slot: i64 = row.get(0);
        if volumes.last().is_none_or(|volume| volume.slot != slot) {
            let mut fallback = release_gap(
                &release_days(&row.get(4)),
                row.get(8),
                today,
                &state.publication_policy,
            );
            if fallback.activity == "active" && row.get::<_, bool>(10) {
                fallback.activity = "unknown";
            }
            volumes.push(Volume {
                slot,
                external_id: row.get(3),
                fallback,
                mappings: Vec::new(),
            });
        }
        if let Some(volume) = volumes.last_mut() {
            volume.mappings.push(Mapping {
                thread_id: row.get(1),
                identity_id: row.get(2),
                match_state: row.get(5),
                series_id: row.get(6),
                modified: row.get(7),
                waiting: row.get(9),
            });
        }
    }
    Ok(volumes)
}

/// Look one volume up once and queue the outcome for each of its mappings.
/// Returns `false` when the provider throttled and the pass must stop.
async fn check_volume(
    state: &Arc<AppState>,
    api_key: Option<&str>,
    today: NaiveDate,
    volume: &Volume,
    report: &mut RefreshReport,
    pending: &mut Pending,
) -> bool {
    let fallback = volume.fallback;
    let Some(api_key) = api_key else {
        if pending.fallback(&volume.mappings, "unavailable", fallback) {
            report.unavailable += 1;
        } else {
            report.skipped += 1;
        }
        return true;
    };
    let Some(comicvine_id) = volume_id(&volume.external_id) else {
        report.failed += 1;
        return true;
    };
    // A waiting no-match keeps its retry clock: its `checked_at` is what makes
    // it due again, so it is neither written nor touched.
    let due: Vec<&Mapping> = volume.mappings.iter().filter(|m| !m.waiting).collect();
    if due.is_empty() {
        report.skipped += 1;
        return true;
    }
    match metron_provider::lookup_series(&state.outbound, api_key, comicvine_id).await {
        Ok(Some(series)) => {
            let mut changed = Vec::new();
            for mapping in due {
                if mapping.matched()
                    && mapping.series_id == Some(series.id)
                    && series.modified.is_some()
                    && mapping.modified == series.modified
                {
                    pending.touch(mapping);
                } else {
                    changed.push(mapping);
                }
            }
            if changed.is_empty() {
                report.skipped += 1;
                return true;
            }
            let issues = metron_provider::issues_in_store_range(
                &state.outbound,
                api_key,
                series.id,
                today,
                today + chrono::Duration::days(SOLICITATION_HORIZON_DAYS),
            )
            .await;
            match issues {
                Ok(issues) => {
                    report.matched += 1;
                    let next = metron_provider::next_solicited(&issues, today);
                    let write = PublicationWrite {
                        match_state: "matched",
                        metron_series_id: Some(series.id),
                        provider_status: series.status,
                        year_end: series.year_end,
                        issue_count: series.issue_count,
                        series_type: series.series_type,
                        provider_modified_at: series.modified,
                        next_issue_number: next.as_ref().map(|issue| issue.number.clone()),
                        next_store_date: next
                            .as_ref()
                            .and_then(|issue| issue.store_date.as_deref())
                            .and_then(parse_day),
                        next_foc_date: next
                            .as_ref()
                            .and_then(|issue| issue.foc_date.as_deref())
                            .and_then(parse_day),
                        fallback,
                        checked_at: Some(Utc::now()),
                    };
                    for mapping in changed {
                        pending.write(mapping, write.clone());
                    }
                }
                Err(metron_provider::MetronFailure::RateLimited { .. }) => return false,
                Err(_) => {
                    report.failed += 1;
                    pending.fallback(changed, "unavailable", fallback);
                }
            }
        }
        // An empty lookup is not evidence that a known series changed status.
        Ok(None) => {
            if pending.fallback(due, "none", fallback) {
                report.missing += 1;
            } else {
                report.skipped += 1;
            }
        }
        Err(metron_provider::MetronFailure::RateLimited { .. }) => return false,
        Err(_) => {
            report.failed += 1;
            pending.fallback(due, "unavailable", fallback);
        }
    }
    true
}

async fn persist(state: &Arc<AppState>, mut pending: Pending) -> Result<(), ApiError> {
    if pending.writes.is_empty() && pending.touches.is_empty() {
        return Ok(());
    }
    let connection = db::checkout(state).await?;
    for (thread_id, identity_id, write) in pending.writes {
        let updated = connection
            .execute(
                sql::UPSERT_SQL,
                &[
                    &thread_id,
                    &identity_id,
                    &write.match_state,
                    &write.metron_series_id,
                    &write.provider_status,
                    &write.year_end,
                    &write.issue_count,
                    &write.series_type,
                    &write.provider_modified_at,
                    &write.next_issue_number,
                    &write.next_store_date,
                    &write.next_foc_date,
                    &write.fallback.activity,
                    &write.fallback.newest,
                    &write.fallback.gap_days,
                    &write.checked_at,
                ],
            )
            .await
            .map_err(db::query_error)?;
        if updated == 0 {
            pending.touches.push((thread_id, identity_id));
        }
    }
    for (thread_id, identity_id) in pending.touches {
        connection
            .execute(sql::TOUCH_SQL, &[&thread_id, &identity_id])
            .await
            .map_err(db::query_error)?;
    }
    Ok(())
}

async fn refresh_at(
    state: &Arc<AppState>,
    user_id: Option<i32>,
    api_key: Option<&str>,
    today: NaiveDate,
    deadline: Option<Instant>,
    manual: bool,
) -> Result<RefreshReport, ApiError> {
    let volumes = select_volumes(state, user_id, today, manual).await?;
    let mut report = RefreshReport::default();
    let mut pending = Pending::default();
    for volume in &volumes {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            break;
        }
        report.checked += 1;
        if !check_volume(state, api_key, today, volume, &mut report, &mut pending).await {
            report.rate_limited = true;
            break;
        }
    }
    persist(state, pending).await?;
    Ok(report)
}
