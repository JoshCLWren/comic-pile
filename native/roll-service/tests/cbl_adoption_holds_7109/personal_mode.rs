use super::*;

#[tokio::test]
async fn source_adoption_seeds_each_readers_default_but_updates_keep_personal_mode() {
    let (state, _guard) = database().await;
    let (token, csrf, _) = test_support::seeded_user::seed_user(&state, "cp-7227-default").await;
    let (other_token, other_csrf, _) =
        test_support::seeded_user::seed_user(&state, "cp-7227-unset").await;
    seed_source(&state).await;
    let preferences = "/api/v2/users/me/preferences";
    let (status, body) = authed_json(
        &state,
        "PATCH",
        preferences,
        &token,
        &csrf,
        Some(json!({"default_reading_list_mode": "unordered"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let payload = json!({
        "entry_decisions": {}, "series_decisions": [], "series_overrides": [],
        "content_hash": "h-7109-hold", "revision_sha": "rev-7109-hold",
        "idempotency_key": "7227-initial"
    });
    let (status, first) = post_commit(&state, &token, &csrf, payload.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let (status, other) = post_commit(&state, &other_token, &other_csrf, payload).await;
    assert_eq!(status, StatusCode::CREATED, "{other}");
    let list_id = first["custom_cbl_list_id"].as_i64().unwrap();
    let other_id = other["custom_cbl_list_id"].as_i64().unwrap();
    assert_ne!(list_id, other_id);

    let reader_path = format!("/api/v2/reading-lists/{list_id}/reader");
    let (status, reader) = authed_json(&state, "GET", &reader_path, &token, &csrf, None).await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["mode"], "unordered");
    let (status, other_reader) = authed_json(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{other_id}/reader"),
        &other_token,
        &other_csrf,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{other_reader}");
    assert_eq!(other_reader["mode"], "strict");
    let eligible = eligible_issue_ids(&state, &token, &csrf).await;
    assert_eq!(eligible.len(), 3);
    assert_eq!(
        eligible_issue_ids(&state, &other_token, &other_csrf)
            .await
            .len(),
        1
    );

    // A different source references the same owned issues but has no linked
    // adoption. Its preview should use the same preference as a new commit.
    let preview_source = SOURCE_LIST_ID + 1;
    let conn = db::checkout(&state).await.unwrap();
    conn.execute(
        "INSERT INTO cbl_source_lists
           (id, source_id, source_path, name, declared_issue_count, content_hash,
            revision_sha, active, created_at, updated_at)
         SELECT $2, source_id, 'DC/Hold/Preview.cbl', 'Preview only', 3,
                'h-7227-preview', revision_sha, TRUE, NOW(), NOW()
         FROM cbl_source_lists WHERE id = $1",
        &[&SOURCE_LIST_ID, &preview_source],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO cbl_source_entries
           (list_id, position, series_name, issue_number, volume_year,
            publication_year, external_issue_identity_id, created_at)
         SELECT $2, position + 1, series_name, issue_number, volume_year,
                publication_year, external_issue_identity_id, NOW()
         FROM cbl_source_entries WHERE list_id = $1",
        &[&SOURCE_LIST_ID, &preview_source],
    )
    .await
    .unwrap();
    let (status, graph) = authed_json(
        &state,
        "POST",
        &format!("/api/v2/cblSources/{preview_source}:previewReadingGraph"),
        &token,
        &csrf,
        Some(json!({"included_positions": [1, 2, 3]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    let rollable = graph["rollable_issue_ids"].as_array().unwrap();
    assert_eq!(rollable.len(), eligible.len(), "{graph}");
    for id in eligible {
        assert!(rollable.contains(&json!(id)), "{graph}");
    }

    let (status, body) = authed_json(
        &state,
        "PATCH",
        preferences,
        &token,
        &csrf,
        Some(json!({"default_reading_list_mode": "strict"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    conn.execute(
        "UPDATE cbl_source_lists SET content_hash = 'h-7227-update', revision_sha = 'rev-7227-update'
         WHERE id = $1",
        &[&SOURCE_LIST_ID],
    )
    .await
    .unwrap();
    drop(conn);
    let (status, updated) = post_commit(
        &state,
        &token,
        &csrf,
        json!({
            "entry_decisions": {}, "series_decisions": [], "series_overrides": [],
            "content_hash": "h-7227-update", "revision_sha": "rev-7227-update",
            "idempotency_key": "7227-update", "list_version": 1
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["custom_cbl_list_id"], list_id);
    let (status, after) = authed_json(&state, "GET", &reader_path, &token, &csrf, None).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["mode"], "unordered");
    assert_eq!(after["entries"], reader["entries"]);
}
