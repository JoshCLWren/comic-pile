//! Durable release-sync run records (#7405).
//!
//! One `release_sync_runs` row per scheduled cron invocation, plus the latest
//! row read by the authenticated status endpoint. Vercel Hobby keeps only one
//! hour of logs, so this table answers "did the daily run happen, and what did
//! it do?" regardless of log retention.

use super::{
    format_synced_at, ScheduledSyncReport, ScheduledUserFailure, SourceSyncFailure,
};
use crate::{db, ApiError, AppState};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::sync::Arc;

/// Latest scheduled release-sync run, exposed inside `GET /api/v2/releases/sync/status`.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReleaseSyncRun {
    pub started_at: String,
    pub finished_at: String,
    pub status: String,
    pub success: bool,
    pub users_total: i32,
    pub users_processed: i32,
    pub users_failed: i32,
    pub users_deferred: i32,
    pub truncated: bool,
    pub duration_ms: i64,
    pub total_sources: i64,
    pub enabled_sources: i64,
    pub checked_sources: i64,
    pub successful_sources: i64,
    pub failed_sources: i64,
    pub issues_checked: i64,
    pub created_issues: i64,
    pub reused_issues: i64,
    pub future_skips: i64,
    pub unknown_date_skips: i64,
    pub conflicts: i64,
    pub issue_failures: i64,
    pub excluded_sources: i64,
    pub skipped_sources: i64,
    pub excluded_issues: i64,
    pub deferred_sources: i64,
    pub failures: Vec<SourceSyncFailure>,
    pub user_failures: Vec<ScheduledUserFailure>,
}

const INSERT_RUN_SQL: &str = "INSERT INTO release_sync_runs (\
     started_at, finished_at, status, success, \
     users_total, users_processed, users_failed, users_deferred, truncated, duration_ms, \
     total_sources, enabled_sources, checked_sources, successful_sources, failed_sources, \
     issues_checked, created_issues, reused_issues, future_skips, unknown_date_skips, \
     conflicts, issue_failures, excluded_sources, skipped_sources, excluded_issues, \
     deferred_sources, failures, user_failures) \
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, \
     $17, $18, $19, $20, $21, $22, $23, $24, $25, $26, $27, $28)";

const LATEST_RUN_SQL: &str = "SELECT started_at, finished_at, status, success, \
     users_total, users_processed, users_failed, users_deferred, truncated, duration_ms, \
     total_sources, enabled_sources, checked_sources, successful_sources, failed_sources, \
     issues_checked, created_issues, reused_issues, future_skips, unknown_date_skips, \
     conflicts, issue_failures, excluded_sources, skipped_sources, excluded_issues, \
     deferred_sources, failures::text, user_failures::text \
     FROM release_sync_runs ORDER BY id DESC LIMIT 1";

/// Insert one row for a finished cron invocation, including `already_running`.
pub(super) async fn persist_run(
    state: &Arc<AppState>,
    started_at: DateTime<Utc>,
    finished_at: DateTime<Utc>,
    report: &ScheduledSyncReport,
) -> Result<(), ApiError> {
    let failures = serde_json::to_value(&report.failures)
        .map_err(|error| ApiError::Internal(format!("encode release sync failures: {error}")))?;
    let user_failures = serde_json::to_value(&report.user_failures)
        .map_err(|error| ApiError::Internal(format!("encode user failures: {error}")))?;
    let success = report.success();
    let connection = db::checkout(state).await?;
    connection
        .execute(
            INSERT_RUN_SQL,
            &[
                &started_at,
                &finished_at,
                &report.status,
                &success,
                &report.users_total,
                &report.users_processed,
                &report.users_failed,
                &report.users_deferred,
                &report.truncated,
                &report.duration_ms,
                &report.total_sources,
                &report.enabled_sources,
                &report.checked_sources,
                &report.successful_sources,
                &report.failed_sources,
                &report.issues_checked,
                &report.created_issues,
                &report.reused_issues,
                &report.future_skips,
                &report.unknown_date_skips,
                &report.conflicts,
                &report.issue_failures,
                &report.excluded_sources,
                &report.skipped_sources,
                &report.excluded_issues,
                &report.deferred_sources,
                &failures,
                &user_failures,
            ],
        )
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// Read the newest cron run row, if any, using the caller's connection.
pub(super) async fn load_latest_run(
    connection: &deadpool_postgres::Object,
) -> Result<Option<ReleaseSyncRun>, ApiError> {
    let row = connection
        .query_opt(LATEST_RUN_SQL, &[])
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let failures: Vec<SourceSyncFailure> = serde_json::from_str(&row.get::<_, String>(26))
        .map_err(|error| ApiError::Internal(format!("decode release sync failures: {error}")))?;
    let user_failures: Vec<ScheduledUserFailure> =
        serde_json::from_str(&row.get::<_, String>(27))
            .map_err(|error| ApiError::Internal(format!("decode user failures: {error}")))?;
    Ok(Some(ReleaseSyncRun {
        started_at: format_synced_at(row.get(0)),
        finished_at: format_synced_at(row.get(1)),
        status: row.get(2),
        success: row.get(3),
        users_total: row.get(4),
        users_processed: row.get(5),
        users_failed: row.get(6),
        users_deferred: row.get(7),
        truncated: row.get(8),
        duration_ms: row.get(9),
        total_sources: row.get(10),
        enabled_sources: row.get(11),
        checked_sources: row.get(12),
        successful_sources: row.get(13),
        failed_sources: row.get(14),
        issues_checked: row.get(15),
        created_issues: row.get(16),
        reused_issues: row.get(17),
        future_skips: row.get(18),
        unknown_date_skips: row.get(19),
        conflicts: row.get(20),
        issue_failures: row.get(21),
        excluded_sources: row.get(22),
        skipped_sources: row.get(23),
        excluded_issues: row.get(24),
        deferred_sources: row.get(25),
        failures,
        user_failures,
    }))
}
