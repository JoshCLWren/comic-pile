//! A shared loose default must never let an invalid personal replacement commit.
use super::*;

#[tokio::test]
async fn replacement_rejects_explicit_cycle_without_rewriting_personal_order() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        "UPDATE custom_cbl_lists SET mode = 'strict' WHERE id = {TARGET_LIST_ID};
         INSERT INTO global_cbl_definitions
           (definition_key, name, mode, authority_user_id, authority_custom_cbl_list_id)
         SELECT 'personal:replacement', name, 'loose', user_id, id
         FROM custom_cbl_lists WHERE id = {TARGET_LIST_ID};
         INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at)
         SELECT id, authority_user_id, authority_custom_cbl_list_id, NOW()
         FROM global_cbl_definitions WHERE definition_key = 'personal:replacement';
         INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin)
         VALUES (NOW(), {ISSUE_B}, {ISSUE_A}, 'reader');"
    )).await.unwrap();
    drop(conn);
    let before = list_ids(&fixture.state, TARGET_LIST_ID).await;
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID, "content_hash": HASH, "revision_sha": REVISION,
            "expected_updated_at": token, "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
            "idempotency_key": "invalid-personal-replacement",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["detail"]
            .as_str()
            .unwrap()
            .contains("Reading constraint cycle"),
        "{body}"
    );
    assert_eq!(list_ids(&fixture.state, TARGET_LIST_ID).await, before);
    assert_eq!(updated_at(&fixture.state, TARGET_LIST_ID).await, token);
    let conn = fixture.state.pool.get().await.unwrap();
    let receipts: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_replacement_snapshots WHERE list_id = $1",
            &[&TARGET_LIST_ID],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(receipts, 0);
}

/// #7811: both writes start with every series wrongly marked blocked.
#[tokio::test]
async fn replacing_and_undoing_refresh_the_blocked_flags() {
    let fixture = setup().await;
    let uri = format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements");
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    block_everything(&fixture.state).await;
    let (status, body) = post(
        &fixture,
        &uri,
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
            "idempotency_key": "flags-flow",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!everything_blocked(&fixture.state).await, "replace");

    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    block_everything(&fixture.state).await;
    let (status, undone) = post(
        &fixture,
        &format!("{uri}:undo"),
        json!({"expected_updated_at": token, "snapshot_id": body["snapshot_id"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{undone}");
    assert!(!everything_blocked(&fixture.state).await, "undo");
}
