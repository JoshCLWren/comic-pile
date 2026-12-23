//! Durable release-sync run records (#7405).
//!
//! One `release_sync_runs` row per scheduled cron invocation, plus the latest
//! row read by the authenticated status endpoint. Vercel Hobby keeps only one
//! hour of logs, so this table answers "did the daily run happen, and what did
//! it do?" regardless of log retention.

use super::{format_synced_at, ScheduledSyncReport, ScheduledUserFailure, SourceSyncFailure};
use crate::{db, ApiError, AppState};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::sync::Arc;
use tokio_postgres::Transaction;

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
     $17, $18, $19, $20, $21, $22, $23, $24, $25, $26, $27, $28) \
     RETURNING id";

const LATEST_RUN_SQL: &str = "SELECT id, started_at, finished_at, status, success, \
     users_total, users_processed, users_failed, users_deferred, truncated, duration_ms, \
     total_sources, enabled_sources, checked_sources, successful_sources, failed_sources, \
     issues_checked, created_issues, reused_issues, future_skips, unknown_date_skips, \
     conflicts, issue_failures, excluded_sources, skipped_sources, excluded_issues, \
     deferred_sources \
     FROM release_sync_runs ORDER BY id DESC LIMIT 1";

const RUN_FAILURES_SQL: &str = "SELECT kind, source_id, reading_list_id, thread_id, \
     volume_id, user_id, message \
     FROM release_sync_run_failures WHERE run_id = $1 ORDER BY kind, ordinal";

const INSERT_SOURCE_FAILURES_SQL: &str = "INSERT INTO release_sync_run_failures (\
     run_id, kind, ordinal, source_id, reading_list_id, thread_id, volume_id, message, \
     occurred_at) \
     SELECT $1, 'source', ordinality::integer, source_id, reading_list_id, thread_id, \
     volume_id, message, $7 \
     FROM unnest($2::integer[], $3::integer[], $4::integer[], $5::integer[], $6::text[]) \
     WITH ORDINALITY AS failure(source_id, reading_list_id, thread_id, volume_id, message, \
     ordinality)";

const INSERT_USER_FAILURES_SQL: &str = "INSERT INTO release_sync_run_failures (\
     run_id, kind, ordinal, user_id, message, occurred_at) \
     SELECT $1, 'user', ordinality::integer, user_id, message, $4 \
     FROM unnest($2::integer[], $3::text[]) \
     WITH ORDINALITY AS failure(user_id, message, ordinality)";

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
    let mut connection = db::checkout(state).await?;
    let transaction = connection.transaction().await.map_err(db::query_error)?;
    let row = transaction
        .query_one(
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
    let run_id: i64 = row.get(0);
    insert_source_failures(&transaction, run_id, &report.failures, finished_at).await?;
    insert_user_failures(&transaction, run_id, &report.user_failures, finished_at).await?;
    transaction.commit().await.map_err(db::query_error)?;
    Ok(())
}

/// Dual-write one typed source-failure row per JSON element, in array order.
async fn insert_source_failures(
    transaction: &Transaction<'_>,
    run_id: i64,
    failures: &[SourceSyncFailure],
    occurred_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    let source_ids: Vec<i32> = failures.iter().map(|failure| failure.source_id).collect();
    let reading_list_ids: Vec<Option<i32>> = failures
        .iter()
        .map(|failure| failure.reading_list_id)
        .collect();
    let thread_ids: Vec<i32> = failures.iter().map(|failure| failure.thread_id).collect();
    let volume_ids: Vec<i32> = failures.iter().map(|failure| failure.volume_id).collect();
    let messages: Vec<&str> = failures
        .iter()
        .map(|failure| failure.error.as_str())
        .collect();
    transaction
        .execute(
            INSERT_SOURCE_FAILURES_SQL,
            &[
                &run_id,
                &source_ids,
                &reading_list_ids,
                &thread_ids,
                &volume_ids,
                &messages,
                &occurred_at,
            ],
        )
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// Dual-write one typed owner-failure row per JSON element, in array order.
async fn insert_user_failures(
    transaction: &Transaction<'_>,
    run_id: i64,
    failures: &[ScheduledUserFailure],
    occurred_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    let user_ids: Vec<i32> = failures.iter().map(|failure| failure.user_id).collect();
    let messages: Vec<&str> = failures
        .iter()
        .map(|failure| failure.error.as_str())
        .collect();
    transaction
        .execute(
            INSERT_USER_FAILURES_SQL,
            &[&run_id, &user_ids, &messages, &occurred_at],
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
    let run_id: i64 = row.get(0);
    let failure_rows = connection
        .query(RUN_FAILURES_SQL, &[&run_id])
        .await
        .map_err(db::query_error)?;
    let mut failures = Vec::new();
    let mut user_failures = Vec::new();
    for failure in failure_rows {
        let kind: String = failure.get(0);
        let message: String = failure.get(6);
        match kind.as_str() {
            "source" => failures.push(SourceSyncFailure {
                source_id: failure.get(1),
                reading_list_id: failure.get(2),
                thread_id: failure.get(3),
                volume_id: failure.get(4),
                error: message,
            }),
            "user" => user_failures.push(ScheduledUserFailure {
                user_id: failure.get(5),
                error: message,
            }),
            other => {
                return Err(ApiError::Internal(format!(
                    "unknown release sync failure kind: {other}"
                )))
            }
        }
    }
    Ok(Some(ReleaseSyncRun {
        started_at: format_synced_at(row.get(1)),
        finished_at: format_synced_at(row.get(2)),
        status: row.get(3),
        success: row.get(4),
        users_total: row.get(5),
        users_processed: row.get(6),
        users_failed: row.get(7),
        users_deferred: row.get(8),
        truncated: row.get(9),
        duration_ms: row.get(10),
        total_sources: row.get(11),
        enabled_sources: row.get(12),
        checked_sources: row.get(13),
        successful_sources: row.get(14),
        failed_sources: row.get(15),
        issues_checked: row.get(16),
        created_issues: row.get(17),
        reused_issues: row.get(18),
        future_skips: row.get(19),
        unknown_date_skips: row.get(20),
        conflicts: row.get(21),
        issue_failures: row.get(22),
        excluded_sources: row.get(23),
        skipped_sources: row.get(24),
        excluded_issues: row.get(25),
        deferred_sources: row.get(26),
        failures,
        user_failures,
    }))
}
