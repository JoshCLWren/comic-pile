#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Exhibition eligibility for `GET /api/v2/creators/showcase` (#7223):
//! the six-rated-issue floor rejects the Scot Eaton case (one rated penciler
//! credit plus one unrated artist credit can never qualify, and another
//! reader's credits on the same comics cannot make a different reader
//! eligible), cover-only creators qualify on the same floors, editor-only
//! credits never exhibit, and each scene returns its normalized credited
//! roles with full-population statistics. Canonical headline-only analytics
//! stay untouched. Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails
//! without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::http::StatusCode;
use creators_showcase_support::*;
use serde_json::{json, Value};

fn credit(id: i64, name: &str, role: &str) -> Value {
    json!({"id": id, "name": name, "role": role})
}

/// One rated, read issue credited as given, with its own stored cover.
async fn rated_issue(
    conn: &Conn,
    user_id: i32,
    title: &str,
    credits: Value,
    rating: f64,
) -> i64 {
    let thread_id = thread(conn, user_id, title, None).await;
    let issue_id = issue(conn, thread_id, "1", 1, "read").await;
    let cover = fixture_cover_url(&format!("{title}.jpg"));
    credit_identity_with_cover(conn, issue_id, &format!("cv-{title}"), credits, &cover).await;
    rate(conn, user_id, thread_id, issue_id, rating).await;
    i64::from(issue_id)
}

#[tokio::test]
async fn showcase_rejects_the_scot_eaton_case_and_reports_credited_roles() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-eligible").await;
    let (token_b, csrf_b, user_b) = register_extra_user(&state, "showcase-eligible-b").await;
    let conn = state.pool.get().await.unwrap();

    // Josh's actual Scot Eaton case as a synthetic fixture: Showcase '96
    // (1996) #4 carries a verified penciler credit, rating 4 and a stored
    // cover; Doom Patrol #70 carries an artist credit and a stored cover but
    // no rating. The unrated issue can never fill the threshold.
    let showcase_thread = thread(&conn, user_id, "Showcase '96 (1996)", None).await;
    let showcase_issue = issue(&conn, showcase_thread, "4", 1, "read").await;
    credit_identity_with_cover(
        &conn,
        showcase_issue,
        "cv-showcase-96-4",
        json!([credit(100, "Scot Eaton", "penciller")]),
        &fixture_cover_url("showcase-96-4.jpg"),
    )
    .await;
    rate(&conn, user_id, showcase_thread, showcase_issue, 4.0).await;
    let doom_thread = thread(&conn, user_id, "Doom Patrol", None).await;
    let doom_issue = issue(&conn, doom_thread, "70", 1, "read").await;
    credit_identity_with_cover(
        &conn,
        doom_issue,
        "cv-doom-patrol-70",
        json!([credit(100, "Scot Eaton", "artist")]),
        &fixture_cover_url("doom-patrol-70.jpg"),
    )
    .await;
    // No rate event: Doom Patrol #70 stays unrated.

    // An established headline creator: six rated issues averaging 4.17.
    seed_rated_series(
        &conn,
        user_id,
        "Known",
        200,
        "Known Writer",
        &[5.0, 4.0, 4.0, 4.0, 4.0, 4.0],
    )
    .await;
    // A cover-only creator: six rated issues credited solely as cover artist.
    let cover_issues: Vec<SeedIssue> = (1..=6)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([credit(300, "Cover Artist", "cover")]),
            cover: Some(&fixture_cover_url(&format!("cover-only-{number}.jpg"))),
            rating: Some(5.0),
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Cover Only", &cover_issues).await;
    // An editor-only creator: six rated issues, no exhibiting role.
    let editor_issues: Vec<SeedIssue> = (1..=6)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([credit(400, "Editor", "editor")]),
            cover: Some(&fixture_cover_url(&format!("editor-only-{number}.jpg"))),
            rating: Some(5.0),
        })
        .collect();
    seed_thread_issues(&conn, user_id, "Edited Only", &editor_issues).await;
    // A rated issue with no creator metadata at all.
    let bare_thread = thread(&conn, user_id, "Uncredited", None).await;
    let bare = issue(&conn, bare_thread, "1", 1, "read").await;
    rate(&conn, user_id, bare_thread, bare, 5.0).await;

    // Another reader piles many Scot Eaton credits and ratings onto their own
    // library. That must never make the first reader eligible.
    let bulk_issues: Vec<SeedIssue> = (1..=7)
        .map(|number| SeedIssue {
            number: number.to_string(),
            credits: json!([credit(100, "Scot Eaton", "penciller")]),
            cover: Some(&fixture_cover_url(&format!("eaton-bulk-{number}.jpg"))),
            rating: Some(4.0),
        })
        .collect();
    seed_thread_issues(&conn, user_b, "Eaton Bulk", &bulk_issues).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert_eq!(
        sorted_scene_keys(&body),
        ["creator:200", "creator:300"],
        "Scot Eaton below the rated floor, editor-only credits never exhibit, \
         cover-only artists qualify on the same floors: {body:?}"
    );
    assert_eq!(scenes.len(), 2);

    // The established creator keeps honest full-population statistics, and
    // cover authorship is never inferred from his interior writer credits.
    let established = scene_for(&body, "creator:200");
    assert_eq!(established["average_rating"], 4.17);
    assert_eq!(established["ratings_count"], 6);
    assert_eq!(established["credited_roles"], json!(["writer"]));
    // The cover-only creator qualifies with the roles the credit contract
    // actually stores.
    let cover_artist = scene_for(&body, "creator:300");
    assert_eq!(cover_artist["average_rating"], 5.0);
    assert_eq!(cover_artist["ratings_count"], 6);
    assert_eq!(cover_artist["credited_roles"], json!(["cover"]));
    assert_eq!(
        cover_artist["issues"]
            .as_array()
            .expect("issues array")
            .len(),
        6
    );

    // The canonical headline-only analytics are untouched: Scot Eaton keeps
    // his honest headline rating in the summaries even though the exhibition
    // floor rejects him.
    let (status, summaries) = send(
        &state,
        get("/api/v2/creators/summaries?keys=creator:100", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert_eq!(summaries["summaries"]["creator:100"]["average_rating"], 4.0);
    assert_eq!(summaries["summaries"]["creator:100"]["ratings_count"], 1);

    // The uncredited rated issue never exhibits in a ranked scene.
    for scene in scenes {
        for issue in scene["issues"].as_array().unwrap() {
            assert_ne!(issue["issue_id"], i64::from(bare), "{body:?}");
        }
    }

    // The bulk reader's own library qualifies Scot Eaton for THEMSELVES —
    // the same credits that do nothing for the first reader.
    let (status, body_b) =
        send(&state, get("/api/v2/creators/showcase", &token_b, &csrf_b)).await;
    assert_eq!(status, StatusCode::OK, "{body_b:?}");
    let bulk_scene = scene_for(&body_b, "creator:100");
    assert_eq!(bulk_scene["ratings_count"], 7);
    assert_eq!(bulk_scene["credited_roles"], json!(["penciler"]));
}