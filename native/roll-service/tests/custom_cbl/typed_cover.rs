//! #7876: issue search reads `comicvine_issues.cover_image_url`. Each metadata
//! key variant still gives the same URL that the old JSON projection gave.

use super::*;
use std::collections::BTreeMap;

/// One metadata variant and the URL that the JSON projection gave for it.
fn variants() -> Vec<(Value, &'static str)> {
    let u = |name: &str| format!("https://cdn.test/{name}.jpg");
    vec![
        (json!({"image_url": u("top")}), "https://cdn.test/top.jpg"),
        (
            json!({"primary_image": u("primary")}),
            "https://cdn.test/primary.jpg",
        ),
        (
            json!({"image": {"original_url": u("original")}}),
            "https://cdn.test/original.jpg",
        ),
        (
            json!({"image": {"super_url": u("super")}}),
            "https://cdn.test/super.jpg",
        ),
        (
            json!({"raw_provider_payload": {"image": {"medium_url": u("raw-medium")}}}),
            "https://cdn.test/raw-medium.jpg",
        ),
        (
            json!({"raw_provider_payload": {"image_url": u("raw-top")}}),
            "https://cdn.test/raw-top.jpg",
        ),
        (
            json!({"raw_provider_payload": {"primary_image": u("raw-primary")}}),
            "https://cdn.test/raw-primary.jpg",
        ),
        (
            json!({"cover_image_url": u("cover")}),
            "https://cdn.test/cover.jpg",
        ),
        // An unsafe first candidate falls through to the next safe one.
        (
            json!({"image_url": "javascript:alert(1)", "image": {"original_url": u("safe")}}),
            "https://cdn.test/safe.jpg",
        ),
        // Padding is trimmed, as the JSON projection trimmed it.
        (
            json!({"image_url": format!("  {}  ", u("padded"))}),
            "https://cdn.test/padded.jpg",
        ),
        // The earlier key wins over `cover_image_url`.
        (
            json!({"image_url": u("first"), "cover_image_url": u("last")}),
            "https://cdn.test/first.jpg",
        ),
        // An empty first size falls through to the next size.
        (
            json!({"image": {"original_url": " ", "super_url": u("next-size")}}),
            "https://cdn.test/next-size.jpg",
        ),
    ]
}

/// Seed one owned thread and one issue per variant, each with a confirmed
/// ComicVine mapping. Returns the expected cover URL per issue id.
async fn seed(conn: &tokio_postgres::Client, user_id: i32) -> BTreeMap<i64, Value> {
    conn.execute(
        "INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (910701, $1, 'Typed Cover Search', 12, 20, 'active',
                 '[]'::json, false, false, false, NOW())",
        &[&user_id],
    )
    .await
    .unwrap();
    let mut expected = BTreeMap::new();
    for (n, (metadata, url)) in variants().into_iter().enumerate() {
        let offset = i32::try_from(n).unwrap();
        let issue_id = 910711 + offset;
        let identity_id = 910731 + offset;
        conn.execute(
            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
             VALUES ($1, 910701, $2, 'unread', NOW(), $3)",
            &[&issue_id, &(offset + 1).to_string(), &(offset + 1)],
        )
        .await
        .unwrap();
        conn.execute(
            "INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ($1, 'comicvine', 'issue', $2, $3, NOW(), NOW())",
            &[&identity_id, &identity_id.to_string(), &metadata],
        )
        .await
        .unwrap();
        conn.execute(
            "INSERT INTO issue_external_identity_mappings
               (issue_id, external_identity_id, status, confidence, evidence_json,
                created_at, updated_at)
             VALUES ($1, $2, 'confirmed', 1.0, '{}'::json, NOW(), NOW())",
            &[&issue_id, &identity_id],
        )
        .await
        .unwrap();
        expected.insert(i64::from(issue_id), json!(url));
    }
    expected
}

async fn search_covers(fixture: &Fixture) -> BTreeMap<i64, Value> {
    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?q=Typed%20Cover%20Search&limit=50",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body.as_array()
        .expect("array body")
        .iter()
        .map(|item| {
            (
                item["issue_id"].as_i64().unwrap(),
                item["cover_image_url"].clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn typed_cover_matches_json_projection_for_every_key_variant() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    let expected = seed(&conn, fixture.user_id).await;
    // Import filled a typed cover for every identity.
    let typed: i64 = conn
        .query_one(
            "SELECT count(*) FROM comicvine_issues
             WHERE external_identity_id BETWEEN 910731 AND 910742
               AND cover_image_url IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed, i64::try_from(expected.len()).unwrap());
    drop(conn);

    assert_eq!(search_covers(&fixture).await, expected);
}

#[tokio::test]
async fn archive_json_alone_no_longer_supplies_a_cover() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    let expected = seed(&conn, fixture.user_id).await;
    // Remove the typed rows and keep the archive JSON, as for an identity
    // that the import could not normalize. Search must not fall back to JSON.
    conn.execute(
        "DELETE FROM comicvine_issues
         WHERE external_identity_id BETWEEN 910731 AND 910742",
        &[],
    )
    .await
    .unwrap();
    drop(conn);

    let covers = search_covers(&fixture).await;
    assert_eq!(covers.len(), expected.len(), "{covers:?}");
    assert!(covers.values().all(Value::is_null), "{covers:?}");
}

#[tokio::test]
async fn issue_search_returns_exact_owned_cover_and_series_identity() {
    let fixture = setup().await;
    let user_id = fixture.user_id;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (910401, {user_id}, 'Mutant X', 1, 10, 'active',
                 '[]'::json, false, false, false, NOW()),
                (910402, {user_id}, 'Mutant X', 1, 11, 'active',
                 '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (910411, 910401, '1', 'unread', NOW(), 1),
                (910421, 910402, '1', 'unread', NOW(), 1);
         INSERT INTO external_identities
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES (910501, 'comicvine', 'issue', '910501',
                 '{{\"image\":{{\"original_url\":\"https://example.test/mutant-x-910411.jpg\"}}}}'::json,
                 NOW(), NOW());
         INSERT INTO issue_external_identity_mappings
           (id, issue_id, external_identity_id, status, confidence, evidence_json, created_at, updated_at)
         VALUES (910601, 910411, 910501, 'confirmed', 1.0, '{{}}'::json, NOW(), NOW());"
    ))
    .await
    .expect("seed cover search fixture");
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?q=Mutant%20X%20%231&limit=10",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let results = body.as_array().expect("array body");
    assert_eq!(results.len(), 2, "{body}");

    let with_cover = results
        .iter()
        .find(|item| item["issue_id"] == json!(910411))
        .expect("issue with cover");
    assert_eq!(with_cover["thread_id"], json!(910401));
    assert_eq!(with_cover["series_name"], json!("Mutant X"));
    assert_eq!(with_cover["issue_number"], json!("1"));
    assert_eq!(
        with_cover["cover_image_url"],
        json!("https://example.test/mutant-x-910411.jpg")
    );

    let without_cover = results
        .iter()
        .find(|item| item["issue_id"] == json!(910421))
        .expect("issue without cover");
    assert_eq!(without_cover["thread_id"], json!(910402));
    assert!(
        without_cover["cover_image_url"].is_null(),
        "unmapped issue should have no cover: {without_cover}"
    );
}
