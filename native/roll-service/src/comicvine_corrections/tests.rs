//! Authority-race regression for global issue correction upserts (#7378).

use super::*;

/// #7378: a higher-numeric-id editor must not overwrite user 1's confirmed
/// global issue decision; the rank-guarded ON CONFLICT keeps
/// `decided_by_user_id` at 1 regardless of which writer commits first.
#[tokio::test]
async fn upsert_global_issue_confirmed_preserves_user_1_authority_under_race() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _db = crate::test_support::reset_for_test(&state).await;
    let mut first = state.pool.get().await.expect("first connection");
    let mut second = state.pool.get().await.expect("second connection");

    first
        .batch_execute(
            r#"INSERT INTO users (id, username, created_at, is_admin, can_edit_comicvine) VALUES (1, 'authority-user-1', now(), true, true), (5, 'authority-user-5', now(), true, true);
                INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, created_at, is_blocked, is_test, manual_creator_credits, queue_position_is_manual) VALUES (10, 1, 'Authority Race Thread', 1, 1, 'active', 1, now(), false, false, '[]', false);
                INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES (100, 10, '1', 'unread', now(), 1);
                INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) VALUES (100, 'comicvine', 'issue', 'issue-100', 'https://comicvine.example/issue-100', '{"name":"Race Issue","issue_number":"1"}'::jsonb, now(), now());"#,
        )
        .await
        .expect("seed authority race fixture");

    let identity_key = "identity:comicvine:issue:issue-100";
    let _ = tokio::join!(
        async {
            let tx = first.transaction().await.expect("user 1 transaction");
            let result =
                upsert_global_issue_confirmed(&tx, 1, 100, "issue-100", "user_confirmed").await;
            if result.is_ok() {
                tx.commit().await.expect("user 1 commit");
            }
            result
        },
        async {
            let tx = second.transaction().await.expect("user 5 transaction");
            let result =
                upsert_global_issue_confirmed(&tx, 5, 100, "issue-100", "user_confirmed").await;
            if result.is_ok() {
                tx.commit().await.expect("user 5 commit");
            }
            result
        }
    );
    let decider: Option<i32> = first
        .query_one(
            "SELECT decided_by_user_id FROM global_comicvine_issue_mappings WHERE identity_key = $1",
            &[&identity_key],
        )
        .await
        .expect("query global issue decision")
        .get(0);
    assert_eq!(
        decider,
        Some(1),
        "user 1's confirmed decision must not be overwritten by a higher-id editor"
    );
}
