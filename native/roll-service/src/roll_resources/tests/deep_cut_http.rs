//! Deep Cut through the mounted eligible read and offer (#6790).
//!
//! Reader one is moved to a d20 with six eligible comics, so the die has
//! fourteen vacancies: one Deep Cut, thirteen Roll Again.

use super::{ints, Fixture, STORED_EPOCH};
use crate::db;
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use deadpool_postgres::Object;
use serde_json::Value;
use tower::ServiceExt;

/// Reading history for reader one's six active threads.
///
/// - 10: started, last read 2026-11-20 (recent).
/// - 20: started, last read 2026-04-01.
/// - 30: never started, queued 2026-06-01.
/// - 40: never started, queued 2026-03-01: the oldest trustworthy date.
/// - 50: started, but one read has no date, so it is not a candidate even
///   though it entered the queue first.
/// - 60: started, last read 2026-05-01, with an ancient activity bump and a
///   fresh rating edit that must not change its rank.
const HISTORY_ROWS: &str = r#"
    -- Reader one turned special faces on (#7528). They are off by default.
    INSERT INTO user_preferences (user_id, special_faces_enabled, created_at, updated_at)
        VALUES (1, true, NOW(), NOW());
    INSERT INTO events (user_id, type, die_after, timestamp)
        VALUES (1, 'manual_die', 20, '2026-12-01 09:00:00+00');
    UPDATE threads SET created_at = CASE id
        WHEN 10 THEN timestamptz '2025-06-01 00:00:00+00'
        WHEN 20 THEN timestamptz '2025-06-02 00:00:00+00'
        WHEN 30 THEN timestamptz '2026-06-01 00:00:00+00'
        WHEN 40 THEN timestamptz '2026-03-01 00:00:00+00'
        WHEN 50 THEN timestamptz '2024-01-01 00:00:00+00'
        WHEN 60 THEN timestamptz '2025-06-03 00:00:00+00'
        ELSE created_at END
    WHERE user_id = 1;
    INSERT INTO issues
        (id, thread_id, position, status, issue_number, created_at, read_at)
    VALUES
        (101, 10, 0, 'read', '0', NOW(), '2026-11-20 00:00:00+00'),
        (201, 20, 0, 'read', '0', NOW(), '2026-04-01 00:00:00+00'),
        (501, 50, 0, 'read', '0', NOW(), '2026-01-01 00:00:00+00'),
        (502, 50, -1, 'read', '-1', NOW(), NULL),
        (601, 60, 0, 'read', '0', NOW(), '2026-05-01 00:00:00+00');
    UPDATE threads
        SET last_activity_at = '2019-01-01 00:00:00+00', last_rating = 5.0
        WHERE id = 60;
"#;

async fn seed_history(fixture: &Fixture) {
    let connection = db::checkout(&fixture.state).await.expect("history seed");
    connection
        .batch_execute(HISTORY_ROWS)
        .await
        .expect("seed reading history");
    drop(Object::take(connection));
}

async fn post_offer(fixture: &Fixture, token: &str, key: &str) -> (StatusCode, Value) {
    let response = fixture
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/roll/offer")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .header("cookie", "csrf_token=synthetic-test-csrf")
                .header("x-csrf-token", "synthetic-test-csrf")
                .body(Body::from(format!(r#"{{"idempotency_key":"{key}"}}"#)))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn deep_cut_faces(plan: &Value) -> Vec<&Value> {
    plan["faces"]
        .as_array()
        .expect("faces array")
        .iter()
        .filter(|face| face["kind"] == "deep_cut")
        .collect()
}

#[tokio::test]
async fn the_eligible_read_ranks_deep_cut_by_actual_reading_history() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    seed_history(&fixture).await;
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);

    let (status, eligible) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(eligible["die"], 20);
    assert_eq!(ints(&eligible, "thread_ids"), vec![10, 20, 30, 40, 50, 60]);
    let plan = &eligible["face_plan"];
    let faces = plan["faces"].as_array().expect("faces array");
    assert_eq!(faces.len(), 20);
    assert_eq!(faces[6]["kind"], "deep_cut", "the first vacancy");
    assert_eq!(
        faces[6]["thread_id"], 40,
        "oldest unstarted beats newer reads"
    );
    assert_eq!(faces[6]["issue_id"], 400, "the exact pair on the die");
    assert_eq!(faces[6]["reason"], "waiting longest to start");
    assert_eq!(deep_cut_faces(plan).len(), 1, "at most one Deep Cut");
    assert!(faces[7..].iter().all(|face| face["kind"] == "roll_again"));
    assert_eq!(ints(plan, "resolving_faces"), (1..=7).collect::<Vec<_>>());

    // Snoozing the winner promotes the next oldest trustworthy date: 20's
    // last read (2026-04-01) beats 60's (2026-05-01) despite 60's ancient
    // activity bump. 50 never wins: one of its reads has no date.
    let (status, snoozed) = fixture
        .get("/api/v2/roll/eligible-issue-ids?snoozed=40", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    let deep_cut = deep_cut_faces(&snoozed["face_plan"]);
    assert_eq!(deep_cut.len(), 1);
    assert_eq!(deep_cut[0]["thread_id"], 20);
    assert_eq!(deep_cut[0]["reason"], "oldest last read");

    // With every trustworthy candidate snoozed, the vacancy is Roll Again.
    let (status, none) = fixture
        .get(
            "/api/v2/roll/eligible-issue-ids?snoozed=10,20,30,40,60",
            Some(&token),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ints(&none, "thread_ids"), vec![50]);
    assert!(deep_cut_faces(&none["face_plan"]).is_empty());

    // Another reader's history never reaches this reader's ranking.
    let two = fixture.token("reader-two", "reader-two-jti", STORED_EPOCH);
    let (status, other) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&two))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(deep_cut_faces(&other["face_plan"]).is_empty());
}

#[tokio::test]
async fn the_offer_draws_on_the_same_deep_cut_plan_and_replays_it() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    seed_history(&fixture).await;
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let (_, eligible) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&token))
        .await;
    let faces = eligible["face_plan"]["faces"]
        .as_array()
        .expect("faces array")
        .clone();

    let (status, offer) = post_offer(&fixture, &token, "roll-offer-deep-cut-0001").await;
    assert_eq!(status, StatusCode::OK, "{offer}");
    assert_eq!(offer["die_size"], 20);
    let landings: Vec<usize> = offer["face_landings"]
        .as_array()
        .expect("landings")
        .iter()
        .map(|value| value.as_u64().expect("face") as usize)
        .collect();
    assert!(!landings.is_empty() && landings.len() <= 3);
    for landing in &landings[..landings.len() - 1] {
        assert_eq!(faces[landing - 1]["kind"], "roll_again");
    }
    // The resolving face is a face of the read's plan, and the comic is the
    // exact pair that face names: a Deep Cut landing resolves to thread 40.
    let resolving = offer["resolving_face"].as_u64().expect("face") as usize;
    let face = &faces[resolving - 1];
    assert_ne!(face["kind"], "roll_again");
    assert_eq!(offer["thread_id"], face["thread_id"]);
    assert_eq!(offer["issue_id"], face["issue_id"]);
    let direct = offer["direct_face"].as_u64().expect("face") as usize;
    assert_eq!(faces[direct - 1]["kind"], "comic");
    assert_eq!(faces[direct - 1]["thread_id"], offer["thread_id"]);

    // Replaying the key returns the stored landing without a second draw.
    let (status, replay) = post_offer(&fixture, &token, "roll-offer-deep-cut-0001").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(replay["face_landings"], offer["face_landings"]);
    assert_eq!(replay["resolving_face"], offer["resolving_face"]);
    assert_eq!(replay["thread_id"], offer["thread_id"]);
}
