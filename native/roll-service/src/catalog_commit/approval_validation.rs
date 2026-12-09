//! Row-level revalidation for approved series-mapping preview rows.
//!
//! The preview token signs a digest of every preview row. The commit must not
//! treat that digest as an all-or-nothing gate: a change to an unapproved row
//! or a newly added roster issue is not a reason to discard valid approvals.
//! This module binds each approved row to the identity signed at preview time
//! and resolves each row independently inside the commit transaction, so a
//! stale or conflicting selected row is refused without rewriting its provider
//! identity and without preventing the remaining approved rows from applying.

use super::{unprocessable, RefusedRow, ERROR_CONFIRMED_MAPPING_CONFLICT};
use crate::{db, ApiError};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) const REASON_ROW_NOT_APPROVABLE: &str = "row_not_approvable";
pub(crate) const REASON_ROW_IDENTITY_CHANGED: &str = "row_identity_changed";
pub(crate) const REASON_CONFIRMED_MAPPING_CONFLICT: &str = "confirmed_mapping_conflict";
pub(crate) const REASON_DUPLICATE_IDENTITY: &str = "duplicate_identity";
pub(crate) const REASON_PROVIDER_MISMATCH: &str = "provider_mismatch";

const ROW_IDENTITY_SEPARATOR: char = '\u{1f}';

pub(crate) struct ValidationOutcome {
    pub applicable: Vec<Value>,
    pub refused: Vec<RefusedRow>,
}

/// Stable digest of the fields that define a row's provider identity.
///
/// `classification` is deliberately excluded: an unapproved row changing its
/// classification must not invalidate a different approved row. Provider
/// identity, issue label and ownership are the signed commitments.
pub(crate) fn row_identity_digest(row: &Value) -> String {
    let field = |key: &str| -> String {
        match row.get(key) {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(value)) => value.clone(),
            Some(Value::Bool(value)) => value.to_string(),
            Some(value) => value.to_string(),
        }
    };
    let row_id = match row.get("issue_id").and_then(Value::as_i64) {
        Some(issue_id) => format!("issue:{issue_id}"),
        None => field("row_id"),
    };
    let issue_label = super::normalized_issue_label(&field("issue_number"))
        .canonical
        .clone();
    let parts = [
        row_id,
        field("issue_id"),
        issue_label,
        field("provider"),
        field("external_id"),
        field("thread_id"),
        field("current_mapping_status"),
        field("metadata_refresh_required"),
    ];
    super::sha256_hex(&parts.join(&ROW_IDENTITY_SEPARATOR.to_string()))
}

/// Per-row digests embedded in a freshly issued preview token.
pub(crate) fn preview_row_identities(rows: &[Value]) -> BTreeMap<String, String> {
    rows.iter()
        .filter_map(|row| {
            row.get("row_id")
                .and_then(Value::as_str)
                .map(|row_id| (row_id.to_owned(), row_identity_digest(row)))
        })
        .collect()
}

/// Row ids that were safe to approve when the preview was signed. A caller
/// approving a row that was never approvable still fails closed; a row that
/// used to be approvable but is no longer so becomes a row-level refusal.
pub(crate) fn preview_approvable_row_ids(rows: &[Value]) -> Vec<String> {
    let mut ids: Vec<String> = rows
        .iter()
        .filter(|row| {
            matches!(
                row.get("classification").and_then(Value::as_str),
                Some("safe_exact_match")
            ) || (row.get("classification").and_then(Value::as_str) == Some("already_confirmed")
                && row
                    .get("metadata_refresh_required")
                    .and_then(Value::as_bool)
                    == Some(true)
                && row.get("_roster_verified").and_then(Value::as_bool) == Some(true))
        })
        .filter_map(|row| row.get("row_id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    ids.sort();
    ids
}

pub(crate) fn signed_approvable_rows(payload: &Value) -> Option<HashSet<String>> {
    let values = payload.get("approvable_row_ids")?.as_array()?;
    Some(
        values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    )
}

/// Read the signed per-row digest map from a preview payload.
///
/// `None` means a legacy token minted before row-level revalidation existed;
/// those tokens keep the whole-plan digest gate. An empty map is a valid
/// preview with no rows and refuses every approval.
pub(crate) fn signed_row_identities(payload: &Value) -> Option<BTreeMap<String, String>> {
    let map = payload.get("row_identities")?.as_object()?;
    Some(
        map.iter()
            .filter_map(|(row_id, value)| {
                value
                    .as_str()
                    .map(|digest| (row_id.clone(), digest.to_owned()))
            })
            .collect(),
    )
}

/// Structured, non-sensitive diagnostics for refused rows. Tokens, API keys
/// and request bodies are never logged; only safe internal identifiers.
pub(crate) fn log_refused_rows(rows: &[RefusedRow]) {
    for row in rows {
        tracing::warn!(
            event = "series_mapping_commit_row_refused",
            reason_code = %row.reason_code,
            correlation_id = %row.correlation_id,
            row_id = %row.row_id,
            issue_id = ?row.issue_id,
            thread_id = ?row.thread_id,
            "approved series-mapping row was not applied"
        );
    }
}

fn issue_ids(rows: &[Value]) -> Vec<i32> {
    let mut ids: Vec<i32> = rows
        .iter()
        .filter_map(|row| {
            row.get("issue_id")
                .and_then(Value::as_i64)
                .and_then(|id| i32::try_from(id).ok())
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn target_identity(row: &Value) -> (String, String) {
    (
        row.get("provider")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        row.get("external_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
    )
}

fn refuse(row: &Value, reason_code: &str, correlation_id: &str, refused: &mut Vec<RefusedRow>) {
    refused.push(RefusedRow {
        row_id: row
            .get("row_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        issue_id: row
            .get("issue_id")
            .and_then(Value::as_i64)
            .and_then(|id| i32::try_from(id).ok()),
        thread_id: row
            .get("thread_id")
            .and_then(Value::as_i64)
            .and_then(|id| i32::try_from(id).ok()),
        reason_code: reason_code.to_owned(),
        correlation_id: correlation_id.to_owned(),
    });
}

/// Validate approved rows against signed preview identity and live DB state.
///
/// Ownership and unknown/forged row ids fail closed with 422, because they are
/// authorization failures rather than stale selections. Stale provider
/// identities, duplicate identities and conflicting confirmed mappings are
/// row-level refusals: they are reported with a reason while other approved
/// rows remain applicable.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn validate_approved_rows(
    conn: &tokio_postgres::Client,
    user_id: i32,
    canonical_rows: &[String],
    plan_rows: &[Value],
    signed: Option<&BTreeMap<String, String>>,
    approvable: Option<&HashSet<String>>,
    provider: &str,
    correlation_id: &str,
) -> Result<ValidationOutcome, ApiError> {
    let rows_by_id: HashMap<String, Value> = plan_rows
        .iter()
        .filter_map(|row| {
            row.get("row_id")
                .and_then(Value::as_str)
                .map(|row_id| (row_id.to_owned(), row.clone()))
        })
        .collect();

    let mut refused: Vec<RefusedRow> = Vec::new();
    let mut candidates: Vec<Value> = Vec::with_capacity(canonical_rows.len());
    for row_id in canonical_rows {
        let Some(row) = rows_by_id.get(row_id) else {
            // Foreign or forged row ids never resolve to an owned plan row.
            return Err(unprocessable("invalid_approved_row"));
        };
        if let Some(approvable) = approvable {
            if !approvable.contains(row_id) {
                // This row was never safe to approve in the signed preview.
                return Err(unprocessable("invalid_approved_row"));
            }
            let no_longer_approvable = super::resolve_approved_row(row_id, &rows_by_id).is_err();
            if no_longer_approvable {
                refuse(row, REASON_ROW_NOT_APPROVABLE, correlation_id, &mut refused);
                continue;
            }
            let Some(expected) = signed.and_then(|map| map.get(row_id)) else {
                return Err(unprocessable("invalid_approved_row"));
            };
            if expected != &row_identity_digest(row) {
                // The signed identity no longer matches the rebuilt row.
                // Refuse this row precisely; never substitute its new id.
                refuse(
                    row,
                    REASON_ROW_IDENTITY_CHANGED,
                    correlation_id,
                    &mut refused,
                );
                continue;
            }
        } else {
            super::resolve_approved_row(row_id, &rows_by_id)?;
        }
        candidates.push(row.clone());
    }

    // Two approved rows must never converge on the same canonical provider
    // issue identity. Reject every row participating in a duplicate instead of
    // choosing one arbitrarily.
    let mut identity_owners: HashMap<(String, String), usize> = HashMap::new();
    let mut duplicate: Vec<bool> = vec![false; candidates.len()];
    for (index, row) in candidates.iter().enumerate() {
        let identity = target_identity(row);
        if let Some(previous) = identity_owners.insert(identity, index) {
            duplicate[previous] = true;
            duplicate[index] = true;
        }
    }
    for (index, row) in candidates.iter().enumerate() {
        if duplicate[index] {
            refuse(row, REASON_DUPLICATE_IDENTITY, correlation_id, &mut refused);
        } else if row.get("provider").and_then(Value::as_str) != Some(provider) {
            refuse(row, REASON_PROVIDER_MISMATCH, correlation_id, &mut refused);
        }
    }

    let ids = issue_ids(&candidates);
    if ids.is_empty() {
        return Ok(ValidationOutcome {
            applicable: Vec::new(),
            refused,
        });
    }
    super::assert_issues_owned(conn, user_id, &candidates).await?;

    // A confirmed mapping to a different identity is a row-level conflict for
    // row-level tokens. Legacy tokens keep the strict whole-request conflict.
    let rows = conn
        .query(
            "SELECT m.issue_id, e.provider, e.external_id
             FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.issue_id = ANY($1) AND m.status = 'confirmed'",
            &[&ids],
        )
        .await
        .map_err(db::query_error)?;
    let mut confirmed: HashMap<i32, HashSet<(String, String)>> = HashMap::new();
    for row in rows {
        let issue_id: i32 = row.get(0);
        let provider: String = row.get(1);
        let external_id: String = row.get(2);
        confirmed
            .entry(issue_id)
            .or_default()
            .insert((provider, external_id));
    }
    for (index, row) in candidates.iter().enumerate() {
        if duplicate[index] {
            continue;
        }
        let row_id = row.get("row_id").and_then(Value::as_str).unwrap_or("");
        if refused.iter().any(|item| item.row_id == row_id) {
            continue;
        }
        let Some(issue_id) = row
            .get("issue_id")
            .and_then(Value::as_i64)
            .and_then(|id| i32::try_from(id).ok())
        else {
            continue;
        };
        let target = target_identity(row);
        if confirmed
            .get(&issue_id)
            .is_some_and(|existing| existing.iter().any(|identity| identity != &target))
        {
            if signed.is_some() {
                refuse(
                    row,
                    REASON_CONFIRMED_MAPPING_CONFLICT,
                    correlation_id,
                    &mut refused,
                );
            } else {
                return Err(crate::ApiError::Conflict(
                    ERROR_CONFIRMED_MAPPING_CONFLICT.to_owned(),
                ));
            }
        }
    }

    let applicable = candidates
        .into_iter()
        .filter(|row| {
            let row_id = row.get("row_id").and_then(Value::as_str).unwrap_or("");
            !refused.iter().any(|item| item.row_id == row_id)
        })
        .collect();
    Ok(ValidationOutcome {
        applicable,
        refused,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        row_id: &str,
        issue_id: i32,
        number: &str,
        external_id: &str,
        classification: &str,
    ) -> Value {
        serde_json::json!({
            "row_id": row_id,
            "issue_id": issue_id,
            "issue_number": number,
            "provider": "comicvine",
            "external_id": external_id,
            "thread_id": 7,
            "current_mapping_status": null,
            "metadata_refresh_required": false,
            "classification": classification,
        })
    }

    #[test]
    fn preview_digest_is_stable_for_unchanged_rows() {
        let rows = vec![row("issue:1", 1, "1", "provider-1", "safe_exact_match")];
        let digests = preview_row_identities(&rows);
        assert_eq!(digests["issue:1"], row_identity_digest(&rows[0]));
        let mut changed = rows[0].clone();
        changed["classification"] = serde_json::json!("needs_review_ambiguous");
        assert_eq!(digests["issue:1"], row_identity_digest(&changed));
        changed["external_id"] = serde_json::json!("provider-2");
        assert_ne!(digests["issue:1"], row_identity_digest(&changed));
    }

    #[test]
    fn legacy_payloads_have_no_signed_row_map() {
        let payload = serde_json::json!({"provider": "comicvine"});
        assert!(signed_row_identities(&payload).is_none());
    }

    #[test]
    fn refused_row_diagnostics_log_reason_correlation_and_safe_ids() {
        use std::io::Write;
        use std::sync::{Arc, Mutex};
        use tracing_subscriber::fmt::MakeWriter;

        #[derive(Clone, Default)]
        struct Buffer(Arc<Mutex<Vec<u8>>>);
        impl Write for Buffer {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl<'a> MakeWriter<'a> for Buffer {
            type Writer = Self;
            fn make_writer(&'a self) -> Self::Writer {
                self.clone()
            }
        }

        let buffer = Buffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buffer.clone())
            .with_ansi(false)
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);
        log_refused_rows(&[RefusedRow {
            row_id: "issue:42".to_owned(),
            issue_id: Some(42),
            thread_id: Some(7),
            reason_code: REASON_ROW_IDENTITY_CHANGED.to_owned(),
            correlation_id: "correlation-abc".to_owned(),
        }]);
        let text = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
        for expected in [
            "row_identity_changed",
            "correlation-abc",
            "issue:42",
            "Some(42)",
            "Some(7)",
        ] {
            assert!(text.contains(expected), "missing {expected}: {text}");
        }
        assert!(!text.contains("preview_token"), "tokens are never logged");
    }
}
