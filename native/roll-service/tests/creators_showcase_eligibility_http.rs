#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Exhibition eligibility for `GET /api/v2/creators/showcase` (#6866): a
//! creator with one rated credited issue, a cover-artist-only creator and an
//! established headline creator all exhibit, while canonical statistics stay
//! honest (headline-only counts, null average below the reliability
//! threshold). Uncredited issues, non-exhibiting roles and another reader's
//! library never exhibit. Requires `RUST_ROLL_TEST_DATABASE_URL` and
//! hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use creators_showcase_support::*;
use serde_json::{json, Value};

fn credit(id: i64, name: &str, role: &str) -> Value {
    json!({"id": id, "name": name, "role": role})
}

/// One rated, read issue credited as given, with its own stored cover.
async fn rated_issue(conn: &Conn, user_id: i32, title: &str, credits: Value, rating: f64) -> i64 {
    let thread_id = thread(conn, user_id, title, None).await;
    let issue_id = issue(conn, thread_id, "1", 1, "read").await;
    let cover = fixture_cover_url(&format!("{title}.jpg"));
    credit_identity_with_cover(conn, issue_id, &format!("cv-{title}"), credits, &cover).await;
    rate(conn, user_id, thread_id, issue_id, rating).await;
    i64::from(issue_id)
}

#[tokio::test]
async fn showcase_exhibits_small_samples_and_cover_artists_with_honest_statistics() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-eligible").await;
    let (token_b, csrf_b, _user_b) = register_extra_user(&state, "showcase-eligible-b").await;
    let conn = state.pool.get().await.unwrap();

    // Established headline creator: five rated issues averaging 4.0.
    seed_rated_series(&conn, user_id, "Known", 100, "Known Writer", &[4.0; 5]).await;
    // One rated, credited issue.
    let single = rated_issue(
        &conn,
        user_id,
        "Single",
        json!([writer(200, "Single")]),
        4.5,
    )
    .await;
    // Cover-artist-only credit, written as ComicVine and manual metadata do.
    let cover_only = rated_issue(
        &conn,
        user_id,
        "Cover",
        json!([credit(300, "Cover Artist", "cover")]),
        5.0,
    )
    .await;
    // Not exhibited: an editor-only credit and a rated issue with no credits.
    rated_issue(
        &conn,
        user_id,
        "Edited",
        json!([credit(400, "Editor", "editor")]),
        5.0,
    )
    .await;
    let bare_thread = thread(&conn, user_id, "Uncredited", None).await;
    let bare = issue(&conn, bare_thread, "1", 1, "read").await;
    rate(&conn, user_id, bare_thread, bare, 5.0).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(
        sorted_scene_keys(&body),
        ["creator:100", "creator:200", "creator:300"],
        "small samples and cover artists exhibit; no editor-only creator: {body:?}"
    );

    // The established creator keeps its canonical average and count.
    let established = scene_for(&body, "creator:100");
    assert_eq!(established["average_rating"], 4.0);
    assert_eq!(established["ratings_count"], 5);
    // One headline rating: honest count, no reliable-looking average.
    let thin = scene_for(&body, "creator:200");
    assert!(thin["average_rating"].is_null(), "{body:?}");
    assert_eq!(thin["ratings_count"], 1);
    assert_eq!(thin["issues"][0]["issue_id"], single);
    // Cover-only: exhibits its art, but a cover credit is not a headline role.
    let cover_artist = scene_for(&body, "creator:300");
    assert!(cover_artist["average_rating"].is_null(), "{body:?}");
    assert_eq!(cover_artist["ratings_count"], 0);
    assert_eq!(cover_artist["issues"][0]["issue_id"], cover_only);
    assert_eq!(cover_artist["issues"][0]["effective_rating"], 5.0);

    // The summary endpoint's canonical numbers are unchanged.
    let path = "/api/v2/creators/summaries?keys=creator:200,creator:300";
    let (status, summaries) = send(&state, get(path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert_eq!(summaries["summaries"]["creator:200"]["average_rating"], 4.5);
    assert_eq!(summaries["summaries"]["creator:200"]["ratings_count"], 1);
    assert!(summaries["summaries"]["creator:300"]["average_rating"].is_null());
    assert_eq!(summaries["summaries"]["creator:300"]["ratings_count"], 0);

    // The uncredited issue never exhibits in a ranked scene.
    for scene in scenes {
        for issue in scene["issues"].as_array().unwrap() {
            assert_ne!(issue["issue_id"], i64::from(bare), "{body:?}");
        }
    }

    // Another reader sees none of this library.
    let (status, other) = send(&state, get("/api/v2/creators/showcase", &token_b, &csrf_b)).await;
    assert_eq!(status, StatusCode::OK, "{other:?}");
    assert!(other["scenes"].as_array().unwrap().is_empty(), "{other:?}");
    assert!(other["fallback"]["issues"].as_array().unwrap().is_empty());
}
