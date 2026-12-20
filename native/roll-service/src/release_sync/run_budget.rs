//! Run budget and evidence for release sync (#7405): the shared wall-clock
//! deadline checked before every source, the report helpers, and the
//! structured log lines every run writes.

use super::SyncReport;
use std::time::{Duration, Instant};

impl SyncReport {
    pub(super) fn empty(total_sources: i64, enabled_sources: i64) -> Self {
        Self {
            total_sources,
            enabled_sources,
            checked_sources: 0,
            successful_sources: 0,
            failed_sources: 0,
            issues_checked: 0,
            created_issues: 0,
            reused_issues: 0,
            future_skips: 0,
            unknown_date_skips: 0,
            conflicts: 0,
            issue_failures: 0,
            excluded_sources: 0,
            excluded_issues: 0,
            skipped_sources: 0,
            deferred_sources: 0,
            truncated: false,
            failures: Vec::new(),
        }
    }

    /// A run succeeded only when every enabled source was attempted and none
    /// of them, nor any issue, failed.
    pub(super) fn succeeded(&self) -> bool {
        !self.truncated && self.failed_sources == 0 && self.issue_failures == 0
    }

    pub(super) fn defer(&mut self, sources: i64) {
        self.deferred_sources += sources;
        self.truncated = true;
    }
}

/// One structured line per per-owner sync, plus one WARN per failed source,
/// so every run leaves evidence in the runtime log (#7405).
pub(super) fn log_user_sync(trigger: &'static str, user_id: i32, report: &SyncReport) {
    tracing::info!(
        trigger,
        user_id,
        success = report.succeeded(),
        enabled_sources = report.enabled_sources,
        checked_sources = report.checked_sources,
        successful_sources = report.successful_sources,
        failed_sources = report.failed_sources,
        deferred_sources = report.deferred_sources,
        truncated = report.truncated,
        issues_checked = report.issues_checked,
        created_issues = report.created_issues,
        reused_issues = report.reused_issues,
        future_skips = report.future_skips,
        unknown_date_skips = report.unknown_date_skips,
        conflicts = report.conflicts,
        issue_failures = report.issue_failures,
        "release sync user report"
    );
    for failure in &report.failures {
        tracing::warn!(
            trigger,
            user_id,
            source_id = failure.source_id,
            thread_id = failure.thread_id,
            volume_id = failure.volume_id,
            error = %failure.error,
            "release sync source failed"
        );
    }
}

/// One structured summary INFO line per scheduled cron invocation (#7405):
/// status, owner counts, source counts, issue counts, skips, truncation and
/// duration. `already_running` invocations log the same line.
pub(super) fn log_cron_run(report: &super::ScheduledSyncReport) {
    tracing::info!(
        success = report.success(),
        status = report.status,
        users_total = report.users_total,
        users_processed = report.users_processed,
        users_failed = report.users_failed,
        users_deferred = report.users_deferred,
        checked_sources = report.checked_sources,
        failed_sources = report.failed_sources,
        deferred_sources = report.deferred_sources,
        created_issues = report.created_issues,
        reused_issues = report.reused_issues,
        future_skips = report.future_skips,
        unknown_date_skips = report.unknown_date_skips,
        truncated = report.truncated,
        duration_ms = report.duration_ms,
        "release sync cron run"
    );
}

/// Time left before `deadline`, or `None` once it has passed.
pub(super) fn time_left(deadline: Option<Instant>) -> Option<Option<Duration>> {
    match deadline {
        None => Some(None),
        Some(deadline) => deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .map(Some),
    }
}

/// Run `work` within what is left of `deadline`; `None` means the deadline
/// passed (before or during the work). Dropping an unfinished source future
/// drops its uncommitted transaction work, which the caller then rolls back.
pub(super) async fn within_deadline<F: std::future::Future>(
    deadline: Option<Instant>,
    work: F,
) -> Option<F::Output> {
    match time_left(deadline)? {
        None => Some(work.await),
        Some(left) => tokio::time::timeout(left, work).await.ok(),
    }
}
