//! In-transaction re-read of the approved rows immediately before any write.
//!
//! The preview plan and the signed row identities are resolved before the
//! commit transaction starts. A concurrent writer can still change an issue's
//! label/thread or confirm a different provider identity in that window. This
//! guard re-reads the current issue row and its confirmed provider mapping
//! inside the transaction, refuses only the stale rows with a row-level reason,
//! and leaves every still-valid approved row applicable. It never rewrites a
//! row onto the current provider identity: a conflicting confirmed mapping is
//! refused, so explicit replacement remains the only overwrite path.

use super::approval_validation::{
    REASON_CONFIRMED_MAPPING_CONFLICT, REASON_PROVIDER_MISMATCH, REASON_ROW_IDENTITY_CHANGED,
};
use super::RefusedRow;
use crate::{db, ApiError};
use serde_json::Value;
use std::collections::HashMap;

/// The issue no longer exists or is no longer owned by the requesting reader.
pub(crate) const REASON_ROW_NOT_APPLICABLE: &str = "row_not_applicable";

struct CurrentIssue {
    issue_number: String,
    thread_id: i32,
}

pub(crate) struct GuardOutcome {
    pub applicable: Vec<Value>,
    pub refused: Vec<RefusedRow>,
}

fn row_text(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Null) | None => String::new(),
        Some(value) => value.to_string(),
    }
}

fn row_issue_id(row: &Value) -> Option<i32> {
    row.get("issue_id")
        .and_then(Value::as_i64)
        .and_then(|id| i32::try_from(id).ok())
}

fn target_identity(row: &Value) -> (String, String) {
    (row_text(row, "provider"), row_text(row, "external_id"))
}

fn refusal_reason(
    row: &Value,
    provider: &str,
    current: Option<&CurrentIssue>,
    confirmed: &[(String, String)],
) -> Option<&'static str> {
    let Some(current) = current else {
        return Some(REASON_ROW_NOT_APPLICABLE);
    };
    let row_thread_id = row
        .get("thread_id")
        .and_then(Value::as_i64)
        .and_then(|id| i32::try_from(id).ok());
    if current.issue_number != row_text(row, "issue_number")
        || row_thread_id != Some(current.thread_id)
    {
        return Some(REASON_ROW_IDENTITY_CHANGED);
    }
    if row.get("provider").and_then(Value::as_str) != Some(provider) {
        return Some(REASON_PROVIDER_MISMATCH);
    }
    let target = target_identity(row);
    if confirmed.iter().any(|identity| identity != &target) {
        return Some(REASON_CONFIRMED_MAPPING_CONFLICT);
    }
    None
}

fn refused_row(row: &Value, reason_code: &str, correlation_id: &str) -> RefusedRow {
    RefusedRow {
        row_id: row_text(row, "row_id"),
        issue_id: row_issue_id(row),
        thread_id: row
            .get("thread_id")
            .and_then(Value::as_i64)
            .and_then(|id| i32::try_from(id).ok()),
        reason_code: reason_code.to_owned(),
        correlation_id: correlation_id.to_owned(),
    }
}

/// Re-read each approved row's current issue identity and confirmed mapping
/// inside `tx`, then split the selection into applicable and refused rows.
pub(crate) async fn revalidate_approved_rows(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    approved_rows: &[Value],
    correlation_id: &str,
    provider: &str,
) -> Result<GuardOutcome, ApiError> {
    let issue_ids: Vec<i32> = approved_rows.iter().filter_map(row_issue_id).collect();
    if issue_ids.is_empty() {
        return Ok(GuardOutcome {
            applicable: Vec::new(),
            refused: Vec::new(),
        });
    }

    let issues = tx
        .query(
            "SELECT i.id, i.issue_number, i.thread_id
             FROM issues i
             JOIN threads t ON t.id = i.thread_id
             WHERE i.id = ANY($1) AND t.user_id = $2",
            &[&issue_ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut current: HashMap<i32, CurrentIssue> = HashMap::with_capacity(issues.len());
    for row in issues {
        current.insert(
            row.get(0),
            CurrentIssue {
                issue_number: row.get(1),
                thread_id: row.get(2),
            },
        );
    }

    let mappings = tx
        .query(
            "SELECT m.issue_id, e.provider, e.external_id
             FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.issue_id = ANY($1) AND m.status = 'confirmed'",
            &[&issue_ids],
        )
        .await
        .map_err(db::query_error)?;
    let mut confirmed: HashMap<i32, Vec<(String, String)>> = HashMap::new();
    for row in mappings {
        confirmed
            .entry(row.get(0))
            .or_default()
            .push((row.get(1), row.get(2)));
    }

    let mut applicable = Vec::with_capacity(approved_rows.len());
    let mut refused = Vec::new();
    for row in approved_rows {
        let Some(issue_id) = row_issue_id(row) else {
            refused.push(refused_row(row, REASON_ROW_NOT_APPLICABLE, correlation_id));
            continue;
        };
        let no_identities: Vec<(String, String)> = Vec::new();
        let identities = confirmed.get(&issue_id).unwrap_or(&no_identities);
        match refusal_reason(row, provider, current.get(&issue_id), identities) {
            Some(reason) => refused.push(refused_row(row, reason, correlation_id)),
            None => applicable.push(row.clone()),
        }
    }
    Ok(GuardOutcome {
        applicable,
        refused,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(issue_id: i32, number: &str, thread_id: i32, external_id: &str) -> Value {
        serde_json::json!({
            "row_id": format!("issue:{issue_id}"),
            "issue_id": issue_id,
            "issue_number": number,
            "thread_id": thread_id,
            "provider": "comicvine",
            "external_id": external_id,
            "classification": "safe_exact_match",
            "current_mapping_status": null,
            "metadata_refresh_required": false,
        })
    }

    fn issue(number: &str, thread_id: i32) -> CurrentIssue {
        CurrentIssue {
            issue_number: number.to_owned(),
            thread_id,
        }
    }

    #[test]
    fn unchanged_identity_and_absent_mapping_is_applicable() {
        let approved = row(1, "1", 7, "issue-1");
        assert_eq!(
            refusal_reason(&approved, "comicvine", Some(&issue("1", 7)), &[]),
            None
        );
    }

    #[test]
    fn changed_label_or_thread_is_refused_as_identity_changed() {
        let approved = row(1, "1", 7, "issue-1");
        assert_eq!(
            refusal_reason(&approved, "comicvine", Some(&issue("2", 7)), &[]),
            Some(REASON_ROW_IDENTITY_CHANGED)
        );
        assert_eq!(
            refusal_reason(&approved, "comicvine", Some(&issue("1", 8)), &[]),
            Some(REASON_ROW_IDENTITY_CHANGED)
        );
    }

    #[test]
    fn different_confirmed_mapping_is_refused_and_never_overwritten() {
        let approved = row(1, "1", 7, "issue-1");
        let confirmed = vec![("comicvine".to_owned(), "issue-9".to_owned())];
        assert_eq!(
            refusal_reason(&approved, "comicvine", Some(&issue("1", 7)), &confirmed),
            Some(REASON_CONFIRMED_MAPPING_CONFLICT)
        );
        let same = vec![("comicvine".to_owned(), "issue-1".to_owned())];
        assert_eq!(
            refusal_reason(&approved, "comicvine", Some(&issue("1", 7)), &same),
            None
        );
    }

    #[test]
    fn missing_issue_and_provider_mismatch_fail_closed() {
        let approved = row(1, "1", 7, "issue-1");
        assert_eq!(
            refusal_reason(&approved, "comicvine", None, &[]),
            Some(REASON_ROW_NOT_APPLICABLE)
        );
        assert_eq!(
            refusal_reason(&approved, "other", Some(&issue("1", 7)), &[]),
            Some(REASON_PROVIDER_MISMATCH)
        );
    }
}
