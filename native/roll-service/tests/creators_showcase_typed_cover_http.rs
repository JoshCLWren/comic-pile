#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7875: the creator showcase reads `comicvine_issues.cover_image_url`, not
//! the archive `metadata_json`. Each metadata key variant still gives the
//! same cover URL that the old JSON projection gave. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[path = "support/comicvine_cover_variants.rs"]
mod cover_variants;
#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use cover_variants::variants;
use creators_showcase_support::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const FIRST_IDENTITY: i32 = 987_500;

/// One creator with one rated issue per variant. Returns the expected cover
/// URL per issue id.
async fn seed(conn: &Conn, user_id: i32) -> BTreeMap<i64, Value> {
    let thread_id = thread(conn, user_id, "Typed Cover Showcase", None).await;
    let mut expected = BTreeMap::new();
    for (n, (mut metadata, url)) in variants().into_iter().enumerate() {
        let number = i32::try_from(n).unwrap() + 1;
        let issue_id = issue(conn, thread_id, &number.to_string(), number, "read").await;
        metadata["creator_credits"] = json!([writer(7875, "Typed Cover Writer")]);
        let identity_id = FIRST_IDENTITY + number;
        conn.execute(
            "INSERT INTO external_identities \
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ($1, 'comicvine', 'issue', $2, $3, NOW(), NOW())",
            &[&identity_id, &identity_id.to_string(), &metadata],
        )
        .await
        .unwrap();
        conn.execute(
            "INSERT INTO issue_external_identity_mappings \
               (issue_id, external_identity_id, status, created_at, updated_at, evidence_json) \
             VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
            &[&issue_id, &identity_id],
        )
        .await
        .unwrap();
        rate(conn, user_id, thread_id, issue_id, 4.5).await;
        expected.insert(i64::from(issue_id), json!(url));
    }
    expected
}

/// Every shown issue's cover URL, from the ranked scenes and the fallback.
fn shown_covers(body: &Value) -> BTreeMap<i64, Value> {
    let scenes = body["scenes"].as_array().expect("scenes array");
    scenes
        .iter()
        .flat_map(|scene| scene["issues"].as_array().expect("issues array"))
        .chain(body["fallback"]["issues"].as_array().into_iter().flatten())
        .map(|issue| {
            (
                issue["issue_id"].as_i64().unwrap(),
                issue["cover_url"].clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn showcase_covers_match_the_json_projection_for_every_key_variant() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-typed-cover").await;
    let conn = state.pool.get().await.unwrap();
    let expected = seed(&conn, user_id).await;
    let typed: i64 = conn
        .query_one(
            "SELECT count(*) FROM comicvine_issues \
             WHERE external_identity_id > $1 AND cover_image_url IS NOT NULL",
            &[&FIRST_IDENTITY],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        typed,
        i64::try_from(expected.len()).unwrap(),
        "import filled every typed cover"
    );
    drop(conn);

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scenes"].as_array().map(Vec::len), Some(1), "{body}");
    assert_eq!(shown_covers(&body), expected);
}

#[tokio::test]
async fn archive_json_alone_no_longer_supplies_a_showcase_cover() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-archive-cover").await;
    let conn = state.pool.get().await.unwrap();
    seed(&conn, user_id).await;
    // Keep the archive JSON and remove the typed rows, as for an identity
    // that the import could not normalize.
    conn.execute(
        "DELETE FROM comicvine_issues WHERE external_identity_id > $1",
        &[&FIRST_IDENTITY],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scenes"].as_array().map(Vec::len), Some(0), "{body}");
    assert!(shown_covers(&body).values().all(Value::is_null), "{body}");
}
