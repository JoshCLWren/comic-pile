//! Sibling-thread preview rows for the mapping plan (#6589).
//!
//! A thread's unmapped sibling issues can be offered as volume matches when
//! the anchor issue carries a confirmed origin. The roster check is what keeps
//! "no matches" honest: without a provider roster the caller must surface
//! `provider_roster_unavailable` instead of silently emitting zero matches.
//!
//! Title and volume/issue metadata come only from the typed
//! `comicvine_issues` and `comicvine_volumes` tables (#7919); the archived
//! `external_identities.metadata_json` is never read here. `row_classify`
//! reads `volume.name` (or `volume_name`) and `issue_number` from
//! `_identity_metadata`; the rebuilt shape preserves both. The volume name
//! is the canonical `comicvine_volumes.name` when a series row exists, else
//! the issue's own typed embedded hint `comicvine_issues.volume_name`
//! (normalized from `volume.name` / `volume_name` at write time), so a
//! mapped sibling whose volume has no series identity keeps the same
//! completeness as the old archive fallback. A sibling with no typed row
//! (unmapped, or an identity that never normalized) keeps a null title and
//! null `_identity_metadata`, exactly as an unmapped sibling did before.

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
                    COALESCE(NULLIF(btrim(cv.name), ''), ci.volume_name)
                        AS volume_name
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

            let title = issue_name.map(|name| serde_json::Value::String(name.to_owned()));

            // Rebuild `_identity_metadata` from typed values only. No typed
            // values at all means null, matching an unmapped sibling.
            let mut meta = serde_json::Map::new();
            if let Some(name) = issue_name {
                meta.insert("name".to_owned(), serde_json::json!(name));
            }
            if let Some(num) = cv_issue_number {
                meta.insert("issue_number".to_owned(), serde_json::json!(num));
            }
            if let Some(vol_name) = volume_name {
                let mut vol = serde_json::Map::new();
                vol.insert("name".to_owned(), serde_json::json!(vol_name));
                meta.insert("volume".to_owned(), serde_json::Value::Object(vol));
            }
            let identity_metadata = if meta.is_empty() {
                Value::Null
            } else {
                serde_json::Value::Object(meta)
            };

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, test_support};
    use std::sync::Arc;

    /// Fixture: one thread with an origin issue (confirmed) and three siblings:
    /// - A mapped sibling with a comicvine_issues typed row (name, issue_number)
    ///   and a comicvine_volumes typed row (volume name).
    /// - An unmapped sibling (no external identity, no typed rows).
    /// - A mapped sibling whose volume has no series identity, so no
    ///   comicvine_volumes row: only the typed comicvine_issues.volume_name
    ///   hint carries the volume name. Its typed name/volume_name are then
    ///   diverged from the archive, so the assertions prove the archive
    ///   `metadata_json` is not read.
    async fn fixture() -> (Arc<crate::AppState>, tokio::sync::MutexGuard<'static, ()>) {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("fixture connection");
        conn.batch_execute(
            r#"
            INSERT INTO users (id, username, created_at) VALUES (1, 'sibling-test', NOW());
            INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
            VALUES (10, 1, 'Test Thread', 0, 1, 'active', NOW());
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (100, 10, '0', 'unread', NOW(), 1),
                   (101, 10, '1', 'unread', NOW(), 2),
                   (102, 10, '2', 'unread', NOW(), 3),
                   (103, 10, '3', 'unread', NOW(), 4);
            -- Series identity: trigger creates comicvine_volumes row
            INSERT INTO external_identities
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES (1000, 'comicvine', 'series', '4050-1000',
                    '{"name":"Test Series"}'::json, NOW(), NOW());
            -- Issue identity for mapped sibling: trigger creates comicvine_issues row
            INSERT INTO external_identities
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES (1001, 'comicvine', 'issue', '4000-1',
                    '{"name":"Mapped Issue","issue_number":"1","volume_id":1000}'::json,
                    NOW(), NOW());
            -- Mapping for the mapped sibling (issue 101)
            INSERT INTO issue_external_identity_mappings
                (id, issue_id, external_identity_id, status, evidence_source, created_at, updated_at)
            VALUES (1001, 101, 1001, 'confirmed', 'test', NOW(), NOW());
            -- Origin issue (100) has a confirmed mapping to the series
            INSERT INTO issue_external_identity_mappings
                (id, issue_id, external_identity_id, status, evidence_source, created_at, updated_at)
            VALUES (1000, 100, 1000, 'confirmed', 'test', NOW(), NOW());
            -- Sibling issue 102 is unmapped (no identity, no typed rows)
            -- Hinted sibling (103): volume 2000 has no series identity, so
            -- the trigger fills comicvine_issues.volume_name from the
            -- embedded volume hint and no comicvine_volumes row joins.
            INSERT INTO external_identities
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES (1002, 'comicvine', 'issue', '4000-3',
                    '{"name":"Archive Hint Issue","issue_number":"3","volume":{"id":2000,"name":"Archive Hint Series"}}'::json,
                    NOW(), NOW());
            INSERT INTO issue_external_identity_mappings
                (id, issue_id, external_identity_id, status, evidence_source, created_at, updated_at)
            VALUES (1002, 103, 1002, 'confirmed', 'test', NOW(), NOW());
            -- Diverge the typed row from the archive: readers must show the
            -- typed values, never the archived ones.
            UPDATE comicvine_issues
            SET name = 'Typed Hint Issue', volume_name = 'Typed Hint Series'
            WHERE external_identity_id = 1002;
            "#,
        )
        .await
        .expect("seed sibling fixture");
        drop(conn);
        (state, guard)
    }

    #[tokio::test]
    async fn load_thread_sibling_rows_reads_typed_comicvine_tables() {
        let (state, _guard) = fixture().await;
        let conn = db::checkout(&state).await.expect("test connection");

        let siblings = load_thread_sibling_rows(&conn, 1, 10, 100)
            .await
            .expect("load siblings");

        // Three siblings: mapped (101), unmapped (102), hinted (103)
        assert_eq!(siblings.len(), 3, "expected 3 siblings, got {}", siblings.len());

        // Mapped sibling (issue 101): title from comicvine_issues.name
        let mapped = siblings.iter().find(|r| r.get("issue_id").and_then(Value::as_i64) == Some(101))
            .expect("mapped sibling not found");
        assert_eq!(
            mapped.get("title").and_then(Value::as_str),
            Some("Mapped Issue"),
            "title should come from comicvine_issues.name"
        );

        // _identity_metadata rebuilt from typed values
        let meta = mapped.get("_identity_metadata").expect("_identity_metadata missing");
        assert!(!meta.is_null(), "_identity_metadata should not be null for mapped sibling");
        assert_eq!(
            meta.get("name").and_then(Value::as_str),
            Some("Mapped Issue"),
            "metadata name should be the issue name"
        );
        assert_eq!(
            meta.get("issue_number").and_then(Value::as_str),
            Some("1"),
            "metadata issue_number should come from comicvine_issues.issue_number"
        );
        assert_eq!(
            meta.get("volume").and_then(|v| v.get("name")).and_then(Value::as_str),
            Some("Test Series"),
            "volume.name should come from comicvine_volumes.name"
        );

        // Unmapped sibling (issue 102): null title, null _identity_metadata
        let unmapped = siblings.iter().find(|r| r.get("issue_id").and_then(Value::as_i64) == Some(102))
            .expect("unmapped sibling not found");
        assert!(
            unmapped.get("title").is_none_or(Value::is_null),
            "unmapped sibling title should be null"
        );
        assert!(
            unmapped.get("_identity_metadata").is_none_or(Value::is_null),
            "unmapped sibling _identity_metadata should be null"
        );

        // Hinted sibling (issue 103): no comicvine_volumes row joins, so
        // volume.name comes from the typed comicvine_issues.volume_name
        // hint, and title from comicvine_issues.name. Both typed values
        // diverge from the archive, proving metadata_json is not read.
        let hinted = siblings.iter().find(|r| r.get("issue_id").and_then(Value::as_i64) == Some(103))
            .expect("hinted sibling not found");
        assert_eq!(
            hinted.get("title").and_then(Value::as_str),
            Some("Typed Hint Issue"),
            "title should come from comicvine_issues.name, not the archive"
        );
        let hinted_meta = hinted.get("_identity_metadata").expect("_identity_metadata missing");
        assert_eq!(
            hinted_meta.get("issue_number").and_then(Value::as_str),
            Some("3"),
            "metadata issue_number should come from comicvine_issues.issue_number"
        );
        assert_eq!(
            hinted_meta.get("volume").and_then(|v| v.get("name")).and_then(Value::as_str),
            Some("Typed Hint Series"),
            "volume.name should come from comicvine_issues.volume_name when no comicvine_volumes row joins"
        );
    }

    #[tokio::test]
    async fn row_classify_completeness_uses_typed_metadata() {
        // Verify that row_classify's completeness check works with the rebuilt
        // _identity_metadata shape: volume.name present + issue_number present
        // means the row is complete (not incomplete).
        let (state, _guard) = fixture().await;
        let conn = db::checkout(&state).await.expect("test connection");

        let siblings = load_thread_sibling_rows(&conn, 1, 10, 100)
            .await
            .expect("load siblings");

        let mapped = siblings.iter().find(|r| r.get("issue_id").and_then(Value::as_i64) == Some(101))
            .expect("mapped sibling");

        let meta = mapped.get("_identity_metadata").expect("_identity_metadata");

        // Simulate what row_classify::attach_verified_roster_metadata reads
        let volume_name = meta
            .get("volume")
            .and_then(|v| v.get("name"))
            .or_else(|| meta.get("volume_name"))
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty());

        let has_issue_number = meta
            .get("issue_number")
            .is_some_and(|v| !v.is_null() && !v.as_str().is_some_and(str::is_empty));

        let incomplete = !has_issue_number || volume_name.is_none();

        assert!(
            !incomplete,
            "mapped sibling with typed volume.name and issue_number should be complete"
        );
        assert_eq!(volume_name, Some("Test Series"));

        // The hinted sibling (no comicvine_volumes row) is complete too:
        // its typed volume_name hint fills volume.name.
        let hinted = siblings.iter().find(|r| r.get("issue_id").and_then(Value::as_i64) == Some(103))
            .expect("hinted sibling");
        let hinted_meta = hinted.get("_identity_metadata").expect("_identity_metadata");
        let hinted_volume = hinted_meta
            .get("volume")
            .and_then(|v| v.get("name"))
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty());
        assert_eq!(hinted_volume, Some("Typed Hint Series"));
        assert!(
            hinted_meta.get("issue_number").and_then(Value::as_str) == Some("3"),
            "hinted sibling with typed hint and issue_number should be complete"
        );
    }
}
