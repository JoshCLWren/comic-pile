//! #7877: the cover pool reads `comicvine_issues.cover_image_url`. Each metadata
//! key variant still gives the same URL that the old JSON projection gave.

use super::*;

/// One metadata variant, its ComicVine id and the URL the JSON projection gave.
fn variants() -> Vec<(&'static str, Value, &'static str)> {
    let u = |name: &str| format!("https://cdn.test/{name}.jpg");
    vec![
        (
            "7001",
            json!({"image_url": u("top")}),
            "https://cdn.test/top.jpg",
        ),
        (
            "7002",
            json!({"primary_image": u("primary")}),
            "https://cdn.test/primary.jpg",
        ),
        (
            "7003",
            json!({"image": {"original_url": u("original")}}),
            "https://cdn.test/original.jpg",
        ),
        (
            "7004",
            json!({"image": {"super_url": u("super")}}),
            "https://cdn.test/super.jpg",
        ),
        (
            "7005",
            json!({"raw_provider_payload": {"image": {"medium_url": u("raw-medium")}}}),
            "https://cdn.test/raw-medium.jpg",
        ),
        (
            "7006",
            json!({"raw_provider_payload": {"image_url": u("raw-top")}}),
            "https://cdn.test/raw-top.jpg",
        ),
        (
            "7007",
            json!({"raw_provider_payload": {"primary_image": u("raw-primary")}}),
            "https://cdn.test/raw-primary.jpg",
        ),
        (
            "7008",
            json!({"cover_image_url": u("cover")}),
            "https://cdn.test/cover.jpg",
        ),
        // An unsafe first candidate falls through to the next safe one.
        (
            "7009",
            json!({"image_url": "javascript:alert(1)", "image": {"original_url": u("safe")}}),
            "https://cdn.test/safe.jpg",
        ),
        // Padding is trimmed, as the JSON projection trimmed it.
        (
            "7010",
            json!({"image_url": format!("  {}  ", u("padded"))}),
            "https://cdn.test/padded.jpg",
        ),
        // The earlier key wins over `cover_image_url`.
        (
            "7011",
            json!({"image_url": u("first"), "cover_image_url": u("last")}),
            "https://cdn.test/first.jpg",
        ),
        // An empty first size falls through to the next size.
        (
            "7012",
            json!({"image": {"original_url": " ", "super_url": u("next-size")}}),
            "https://cdn.test/next-size.jpg",
        ),
    ]
}

#[tokio::test]
async fn typed_cover_matches_json_projection_for_every_key_variant() {
    let (state, token, owner, _guard) = setup_user("typed").await;
    let conn = state.pool.get().await.unwrap();
    let tid = thread(&conn, owner, "Typed covers", 1).await;
    let mut expected = std::collections::BTreeMap::new();
    for (n, (external_id, metadata, url)) in variants().into_iter().enumerate() {
        let issue_id = issue(&conn, tid, &(n + 1).to_string(), "unread", n as i32 + 1).await;
        mark_read(&conn, issue_id).await;
        let identity_id = identity(&conn, external_id, metadata).await;
        mapping(&conn, issue_id, identity_id, "confirmed").await;
        expected.insert(i64::from(issue_id), url.to_string());
    }
    // Import filled the typed row for every identity.
    let typed: i64 = conn
        .query_one(
            "SELECT count(*) FROM comicvine_issues cv
             JOIN external_identities ei ON ei.id = cv.external_identity_id
             WHERE ei.external_id LIKE '70%' AND cv.cover_image_url IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed, expected.len() as i64);

    let (status, body) = get(&state, &token, "/api/v2/ambientCovers?limit=60").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let got: std::collections::BTreeMap<i64, String> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["issue_id"].as_i64().unwrap(),
                item["image_url"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(got, expected);
}

#[tokio::test]
async fn archive_json_alone_no_longer_supplies_a_cover() {
    let (state, token, owner, _guard) = setup_user("archive").await;
    let conn = state.pool.get().await.unwrap();
    let tid = thread(&conn, owner, "Archive only", 1).await;
    let issue_id = read_with_cover(&conn, tid, 1, "https://cdn.test/archive.jpg").await;
    // Remove the typed row and keep the archive JSON, as for an identity that
    // the import could not normalize. The pool must not fall back to JSON.
    conn.execute(
        "DELETE FROM comicvine_issues cv USING issue_external_identity_mappings iem
         WHERE iem.issue_id = $1 AND cv.external_identity_id = iem.external_identity_id",
        &[&issue_id],
    )
    .await
    .unwrap();
    let (status, body) = get(&state, &token, "/api/v2/ambientCovers").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["items"].as_array().unwrap().len(), 0, "{body:?}");
}
