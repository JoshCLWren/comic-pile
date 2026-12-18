use super::*;

#[tokio::test]
async fn a_delayed_source_update_cannot_recreate_a_removed_personal_list() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7240-update").await;
    seed_source(&state).await;
    let payload = json!({
        "entry_decisions": {}, "series_decisions": [], "series_overrides": [],
        "content_hash": "h-7109-hold", "revision_sha": "rev-7109-hold",
        "idempotency_key": "7240-before-delete",
    });
    let (status, first) = post_commit(&state, &token, &csrf, payload.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let list_id = first["custom_cbl_list_id"].as_i64().unwrap();
    let (status, _) = authed_json(
        &state,
        "DELETE",
        &format!("/api/v2/reading-lists/{list_id}"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let mut update = payload.clone();
    update["list_version"] = json!(1);
    update["idempotency_key"] = json!("7240-delayed-update");
    let (status, refused) = post_commit(&state, &token, &csrf, update).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");

    let conn = db::checkout(&state).await.unwrap();
    let exists: bool = conn
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM custom_cbl_source_links WHERE user_id = $1)
                    OR EXISTS (SELECT 1 FROM cbl_adoption_receipts WHERE user_id = $1)",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !exists,
        "the stale Update must leave no personal adoption or receipt"
    );
    drop(conn);

    let mut fresh = payload;
    fresh["idempotency_key"] = json!("7240-fresh-add");
    let (status, added) = post_commit(&state, &token, &csrf, fresh).await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    let new_id = added["custom_cbl_list_id"].as_i64().unwrap();
    assert_ne!(new_id, list_id);
    assert_eq!(
        added["created_positions"],
        json!([]),
        "fresh Add reuses preserved issues"
    );
}
