//! Sibling-thread preview rows for the mapping plan (#6589).
//!
//! A thread's unmapped sibling issues can be offered as volume matches when
//! the anchor issue carries a confirmed origin. The roster check is what keeps
//! "no matches" honest: without a provider roster the caller must surface
//! `provider_roster_unavailable` instead of silently emitting zero matches.
//!
//! Title and volume/issue metadata come from the typed `comicvine_issues` and
//! `comicvine_volumes` tables (#7919), not the archived `metadata_json`.
//! `row_classify` reads `volume.name` (or `volume_name`) and `issue_number`
//! from `_identity_metadata`; the rebuilt shape preserves both.

use super::issue_label::normalized_issue_label;
use super::{matching_roster, roster_labels};
use crate::{db, ApiError};
use serde_json::Value;

pub(super) async fn load_thread_sibling_rows(
    conn: &tokio_postgres::Client,
    user_id: i32,
    thread_id: i32,
    origin_issue_id: i32,
) -> Result<Vec<Value>, ApiError> {
    let siblings = conn
        .query(
            "SELECT i.id, i.issue_number, i.thread_id, t.title,
                    m.status, e.provider, e.external_id, m.confidence,
                    ci.name AS issue_name,
                    ci.issue_number AS cv_issue_number,
                    cv.name AS volume_name
             FROM issues i
             JOIN threads t ON t.id = i.thread_id AND t.user_id = $2
             LEFT JOIN issue_external_identity_mappings m ON m.issue_id = i.id
             LEFT JOIN external_identities e ON e.id = m.external_identity_id
             LEFT JOIN comicvine_issues ci ON ci.external_identity_id = e.id
             LEFT JOIN comicvine_volumes cv ON cv.comicvine_id = ci.volume_comicvine_id
             WHERE i.thread_id = $1 AND i.id <> $3
             ORDER BY i.position, i.id",
            &[&thread_id, &user_id, &origin_issue_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(siblings
        .iter()
        .map(|row| {
            let issue_name: Option<&str> = row.get(8);
            let cv_issue_number: Option<&str> = row.get(9);
            let volume_name: Option<&str> = row.get(10);

            // Rebuild _identity_metadata from typed values so row_classify
            // (reads volume.name and issue_number) and the preview response
            // behave exactly as before.
            let identity_metadata = match issue_name {
                Some(name) => {
                    let mut meta = serde_json::Map::new();
                    meta.insert("name".to_owned(), serde_json::json!(name));
                    if let Some(num) = cv_issue_number {
                        meta.insert("issue_number".to_owned(), serde_json::json!(num));
                    }
                    if let Some(vol_name) = volume_name {
                        let mut vol = serde_json::Map::new();
                        vol.insert("name".to_owned(), serde_json::json!(vol_name));
                        meta.insert(
                            "volume".to_owned(),
                            serde_json::Value::Object(vol),
                        );
                    }
                    serde_json::Value::Object(meta)
                }
                None => Value::Null,
            };

            let title = issue_name.map(serde_json::Value::String);

            serde_json::json!({
                "issue_id": row.get::<_, i32>(0),
                "issue_number": row.get::<_, Option<String>>(1),
                "title": title,
                "thread_id": row.get::<_, Option<i32>>(2),
                "thread_title": row.get::<_, Option<String>>(3),
                "current_mapping_status": row.get::<_, Option<String>>(4),
                "provider": row.get::<_, Option<String>>(5),
                "external_id": row.get::<_, Option<String>>(6),
                "confidence": row.get::<_, Option<f64>>(7),
                "_identity_metadata": identity_metadata,
            })
        })
        .collect())
}

pub(super) fn build_sibling_mapping_rows(
    siblings: &[Value],
    roster: &[Value],
    provider: &str,
) -> Vec<Value> {
    let roster_labels = roster_labels(roster);
    let mut result = Vec::new();
    for issue in siblings {
        let number = issue
            .get("issue_number")
            .and_then(Value::as_str)
            .unwrap_or("");
        if number.is_empty() {
            continue;
        }
        // Confirmed sibling evidence cannot be overwritten by a new volume
        // proposal, even if the provider roster has another issue number.
        if issue.get("current_mapping_status").and_then(Value::as_str) == Some("confirmed") {
            result.push(issue.clone());
            continue;
        }
        let label = normalized_issue_label(number);
        let matching = matching_roster(&label, roster, &roster_labels);
        let matching_len = matching.len();
        let mut row = issue.clone();
        let state = match matching_len {
            1 => {
                if let Some(matched) = matching.first() {
                    if let Some(obj) = row.as_object_mut() {
                        obj.insert("provider".to_owned(), serde_json::json!(provider));
                        obj.insert(
                            "external_id".to_owned(),
                            matched.get("external_id").cloned().unwrap_or(Value::Null),
                        );
                        let old_title = obj.get("title").cloned().unwrap_or(Value::Null);
                        obj.insert(
                            "title".to_owned(),
                            matched
                                .get("title")
                                .filter(|v| !v.is_null())
                                .cloned()
                                .unwrap_or(old_title),
                        );
                        obj.insert(
                            "confidence".to_owned(),
                            matched.get("confidence").cloned().unwrap_or(Value::Null),
                        );
                    }
                }
                "unique"
            }
            n if n > 1 => "duplicate",
            _ => "none",
        };
        if let Some(obj) = row.as_object_mut() {
            obj.insert("_sibling_roster".to_owned(), serde_json::json!(state));
        }
        result.push(row);
    }
    result
}
