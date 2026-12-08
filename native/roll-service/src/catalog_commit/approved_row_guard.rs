//! In-transaction guard for approved series-mapping rows.
//!
//! Row-level revalidation happens before persistence. This guard closes the
//! remaining window: it locks the approved issue rows and re-reads their
//! confirmed provider mappings inside the same transaction that writes them,
//! so sibling commits cannot confirm different identities for one issue.

use super::{
    conflict, unprocessable, ERROR_CONFIRMED_MAPPING_CONFLICT, ERROR_INVALID_APPROVED_ROW,
};
use crate::{db, ApiError};
use serde_json::Value;

/// Refuse the commit when an approved row's issue already has a confirmed
/// mapping to a different provider identity.
///
/// The issue row lock serializes sibling commits: the loser observes the
/// winner's committed mapping instead of writing a second confirmed identity.
/// Ownership is rechecked under the same lock.
pub(crate) async fn refuse_confirmed_mapping_conflicts(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    approved_rows: &[Value],
) -> Result<(), ApiError> {
    let mut issue_ids: Vec<i32> = approved_rows
        .iter()
        .filter_map(|row| {
            row.get("issue_id")
                .and_then(Value::as_i64)
                .and_then(|id| i32::try_from(id).ok())
        })
        .collect();
    issue_ids.sort_unstable();
    issue_ids.dedup();
    if issue_ids.is_empty() {
        return Ok(());
    }
    let owned = tx
        .query(
            "SELECT i.id FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE i.id = ANY($1) AND t.user_id = $2
             ORDER BY i.id FOR UPDATE OF i",
            &[&issue_ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    if owned.len() != issue_ids.len() {
        return Err(unprocessable(ERROR_INVALID_APPROVED_ROW));
    }
    let confirmed = tx
        .query(
            "SELECT m.issue_id, e.provider, e.external_id
             FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.issue_id = ANY($1) AND m.status = 'confirmed'",
            &[&issue_ids],
        )
        .await
        .map_err(db::query_error)?;
    let conflicting = approved_rows.iter().any(|row| {
        let Some(issue_id) = row.get("issue_id").and_then(Value::as_i64) else {
            return false;
        };
        let provider = row.get("provider").and_then(Value::as_str).unwrap_or("");
        let external_id = row.get("external_id").and_then(Value::as_str).unwrap_or("");
        confirmed.iter().any(|mapping| {
            mapping.get::<_, i32>(0) as i64 == issue_id
                && (mapping.get::<_, String>(1) != provider
                    || mapping.get::<_, String>(2) != external_id)
        })
    });
    if conflicting {
        return Err(conflict(ERROR_CONFIRMED_MAPPING_CONFLICT));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::persist_commit_series_mapping_handler;
    use super::*;

    #[tokio::test]
    async fn a_confirmed_sibling_identity_is_refused_inside_the_transaction() {
        let state = crate::test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&state).await;
        let mut connection = state.pool.get().await.expect("database connection");
        connection
            .batch_execute(
                r#"INSERT INTO users (id, username, created_at, is_admin)
                 VALUES (1, 'catalog-commit-guard', now(), false);
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, queue_position, status,
                      total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                      queue_position_is_manual)
                 VALUES (20, 1, 'Guarded Series', 1, 1, 'active', 1, now(), false,
                         false, '[]', false);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (200, 20, '1', 'unread', now(), 1);
                 INSERT INTO external_identities
                     (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                 VALUES ('comicvine', 'issue', 'confirmed-200', '{}'::json, now(), now()),
                        ('comicvine', 'issue', 'other-200', '{}'::json, now(), now());
                 INSERT INTO issue_external_identity_mappings
                     (issue_id, external_identity_id, status, evidence_source, confidence,
                      created_at, updated_at, evidence_json)
                 SELECT 200, id, 'confirmed', 'test', 1.0, now(), now(), '{}'::json
                 FROM external_identities WHERE external_id = 'confirmed-200';"#,
            )
            .await
            .expect("seed guard scenario");
        let approved = vec![serde_json::json!({
            "issue_id": 200, "issue_number": "1", "thread_id": 20,
            "provider": "comicvine", "external_id": "other-200",
            "classification": "safe_exact_match", "row_id": "issue:200"
        })];
        let result = persist_commit_series_mapping_handler(
            &mut connection,
            1,
            &approved,
            "comicvine",
            "series-20",
            "guard-key",
            "guard-fingerprint",
            &approved,
            None,
            &[],
        )
        .await;
        assert!(matches!(
            result,
            Err(ApiError::Conflict(code)) if code == ERROR_CONFIRMED_MAPPING_CONFLICT
        ));
        let mappings: i64 = connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings WHERE issue_id = 200",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(mappings, 1, "the conflicting identity must not be written");
        let receipts: i64 = connection
            .query_one("SELECT count(*) FROM catalog_commit_receipts", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(receipts, 0, "a refused commit writes no receipt");
    }
}
