//! Finish Him! through the thread edit, the mounted eligible read and the
//! offer (#6795).
//!
//! Reader one is moved to a d20 with six eligible comics, so the die has
//! fourteen vacancies: one Deep Cut, one Finish Him!, twelve Roll Again.

use super::{ints, Fixture, STORED_EPOCH};
use crate::db;
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use deadpool_postgres::Object;
use serde_json::Value;
use tower::ServiceExt;

/// Completion evidence for reader one's threads. Each fixture thread already
/// has one unread issue (`id * 10`).
///
/// - 20: 3 tracked, 2 read, total 3: 1 left, 67% read. Marked by the test.
/// - 30: 2 tracked, 1 read, total 2: 1 left, 50% read. Marked.
/// - 10: 3 tracked but total 4: inconsistent coverage. Marked.
/// - 40: 1 tracked, none read: unstarted. Marked.
/// - 50: 2 tracked, 1 read, total 2: qualifies on counts but is not marked.
/// - 60: untouched.
const RUN_ROWS: &str = r#"
    -- Reader one turned special faces on (#7528). They are off by default.
    INSERT INTO user_preferences (user_id, special_faces_enabled, created_at, updated_at)
        VALUES (1, true, NOW(), NOW());
    INSERT INTO events (user_id, type, die_after, timestamp)
        VALUES (1, 'manual_die', 20, '2026-12-01 09:00:00+00');
    INSERT INTO issues
        (id, thread_id, position, status, issue_number, created_at, read_at)
    VALUES
        (201, 20, -2, 'read', '-2', NOW(), '2026-04-01 00:00:00+00'),
        (202, 20, -1, 'read', '-1', NOW(), '2026-04-02 00:00:00+00'),
        (301, 30, 0, 'read', '0', NOW(), '2026-05-01 00:00:00+00'),
        (101, 10, -1, 'read', '-1', NOW(), '2026-06-01 00:00:00+00'),
        (102, 10, 0, 'read', '0', NOW(), '2026-06-02 00:00:00+00'),
        (501, 50, 0, 'read', '0', NOW(), '2026-07-01 00:00:00+00');
    UPDATE threads SET total_issues = CASE id
        WHEN 20 THEN 3 WHEN 30 THEN 2 WHEN 10 THEN 4 WHEN 40 THEN 1
        WHEN 50 THEN 2 ELSE total_issues END
    WHERE user_id = 1;
    UPDATE threads SET publishing_run_complete = true WHERE id IN (30, 10, 40);
"#;

async fn seed_runs(fixture: &Fixture) {
    let connection = db::checkout(&fixture.state).await.expect("run seed");
    connection
        .batch_execute(RUN_ROWS)
        .await
        .expect("seed completion evidence");
    drop(Object::take(connection));
}

async fn execute(fixture: &Fixture, sql: &str) {
    let connection = db::checkout(&fixture.state).await.expect("update");
    connection
        .batch_execute(sql)
        .await
        .expect("update statement");
    drop(Object::take(connection));
}

async fn send(
    fixture: &Fixture,
    method: &str,
    uri: &str,
    token: &str,
    body: String,
) -> (StatusCode, Value) {
    let response = fixture
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .header("cookie", "csrf_token=synthetic-test-csrf")
                .header("x-csrf-token", "synthetic-test-csrf")
                .body(Body::from(body))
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

async fn mark(
    fixture: &Fixture,
    token: &str,
    thread_id: i32,
    complete: bool,
) -> (StatusCode, Value) {
    send(
        fixture,
        "PATCH",
        &format!("/api/v2/threads/{thread_id}"),
        token,
        format!(
            r#"{{"publishing_run_complete":{complete},"update_mask":["publishing_run_complete"]}}"#
        ),
    )
    .await
}

fn faces_of<'a>(plan: &'a Value, kind: &str) -> Vec<&'a Value> {
    plan["faces"]
        .as_array()
        .expect("faces array")
        .iter()
        .filter(|face| face["kind"] == kind)
        .collect()
}

async fn stored_flag(fixture: &Fixture, thread_id: i32) -> bool {
    let connection = db::checkout(&fixture.state).await.expect("flag read");
    let row = connection
        .query_one(
            "SELECT publishing_run_complete FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .expect("thread row");
    let flag = row.get(0);
    drop(Object::take(connection));
    flag
}

#[tokio::test]
async fn the_thread_edit_marks_a_run_and_the_read_ranks_finish_him() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    seed_runs(&fixture).await;
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let two = fixture.token("reader-two", "reader-two-jti", STORED_EPOCH);

    // Another reader cannot mark reader one's thread, or learn it exists.
    let (status, _) = mark(&fixture, &two, 20, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!stored_flag(&fixture, 20).await);

    // The owner marks thread 20 through the existing metadata edit.
    let (status, thread) = mark(&fixture, &token, 20, true).await;
    assert_eq!(status, StatusCode::OK, "{thread}");
    assert_eq!(thread["publishing_run_complete"], true);
    let (status, detail) = fixture.get("/api/v2/threads/20", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["publishing_run_complete"], true);
    let (_, other) = fixture.get("/api/v2/threads/60", Some(&token)).await;
    assert_eq!(
        other["publishing_run_complete"], false,
        "unknown by default"
    );

    let (status, eligible) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(eligible["die"], 20);
    assert_eq!(ints(&eligible, "thread_ids"), vec![10, 20, 30, 40, 50, 60]);
    let plan = &eligible["face_plan"];
    let faces = plan["faces"].as_array().expect("faces array");
    assert_eq!(faces.len(), 20);
    assert_eq!(
        faces[6]["kind"], "deep_cut",
        "Deep Cut takes the first vacancy"
    );
    assert_eq!(
        faces[7]["kind"], "finish_him",
        "Finish Him! takes the second"
    );
    // 20 and 30 both have one issue left; 20 has read the larger share.
    assert_eq!(faces[7]["thread_id"], 20);
    assert_eq!(faces[7]["issue_id"], 200, "the exact pair on the die");
    assert_eq!(faces[7]["reason"], "1 issue left");
    assert_eq!(faces_of(plan, "finish_him").len(), 1, "at most one");
    assert_eq!(faces_of(plan, "roll_again").len(), 12);

    // Snoozing 20 promotes 30. 10 (inconsistent coverage), 40 (unstarted)
    // and 50 (unmarked) never qualify.
    let (_, snoozed) = fixture
        .get("/api/v2/roll/eligible-issue-ids?snoozed=20", Some(&token))
        .await;
    let finish = faces_of(&snoozed["face_plan"], "finish_him");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0]["thread_id"], 30);
    let (_, none) = fixture
        .get(
            "/api/v2/roll/eligible-issue-ids?snoozed=20,30",
            Some(&token),
        )
        .await;
    assert!(faces_of(&none["face_plan"], "finish_him").is_empty());

    // Clearing the mark returns the run to unknown.
    let (status, cleared) = mark(&fixture, &token, 30, false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cleared["publishing_run_complete"], false);
    let (_, unmarked) = fixture
        .get("/api/v2/roll/eligible-issue-ids?snoozed=20", Some(&token))
        .await;
    assert!(faces_of(&unmarked["face_plan"], "finish_him").is_empty());

    // Reader one's marks never reach reader two's die.
    let (status, other) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&two))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(faces_of(&other["face_plan"], "finish_him").is_empty());
}

#[tokio::test]
async fn the_offer_draws_on_the_same_finish_him_plan_and_replays_it() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    seed_runs(&fixture).await;
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let (_, eligible) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&token))
        .await;
    let faces = eligible["face_plan"]["faces"]
        .as_array()
        .expect("faces array")
        .clone();
    assert_eq!(faces[7]["kind"], "finish_him");
    assert_eq!(faces[7]["thread_id"], 30, "only 30 is marked here");

    let key = r#"{"idempotency_key":"roll-offer-finish-him-0001"}"#;
    let (status, offer) = send(&fixture, "POST", "/api/v2/roll/offer", &token, key.into()).await;
    assert_eq!(status, StatusCode::OK, "{offer}");
    assert_eq!(offer["die_size"], 20);
    let resolving = offer["resolving_face"].as_u64().expect("face") as usize;
    let face = &faces[resolving - 1];
    assert_ne!(face["kind"], "roll_again");
    assert_eq!(offer["thread_id"], face["thread_id"]);
    assert_eq!(offer["issue_id"], face["issue_id"]);
    let direct = offer["direct_face"].as_u64().expect("face") as usize;
    assert_eq!(faces[direct - 1]["kind"], "comic");
    assert_eq!(faces[direct - 1]["thread_id"], offer["thread_id"]);

    // Replaying the key returns the stored landing without a second draw.
    let (status, replay) = send(&fixture, "POST", "/api/v2/roll/offer", &token, key.into()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(replay["face_landings"], offer["face_landings"]);
    assert_eq!(replay["resolving_face"], offer["resolving_face"]);
    assert_eq!(replay["thread_id"], offer["thread_id"]);
}

/// Combined all-three-actions regression (#6795): an unreleased frontier
/// and an off-die run never win Finish Him!, and once released the same
/// marked run takes its place beside Deep Cut and Roll Again.
#[tokio::test]
async fn unreleased_and_off_die_runs_never_win_the_combined_plan() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    seed_runs(&fixture).await;
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);

    // Unreleased exclusion (#6657): thread 30 is marked and would win
    // Finish Him! with one issue left, but its frontier issue 300 carries
    // a future on-sale date, so the release gate keeps it off the die.
    // No other marked run qualifies (10 has inconsistent coverage, 40 is
    // unstarted) and 50 qualifies on counts but is unmarked.
    execute(
        &fixture,
        "UPDATE issues SET on_sale_date = '2099-01-01' WHERE id = 300",
    )
    .await;
    let (status, eligible) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !ints(&eligible, "thread_ids").contains(&30),
        "an unreleased frontier is not on the die: {eligible}"
    );
    assert!(
        faces_of(&eligible["face_plan"], "finish_him").is_empty(),
        "an unreleased run never wins Finish Him!"
    );

    // Future-release rule: once the on-sale day has passed the same run
    // is released onto the die and wins Finish Him! in the combined plan
    // (Deep Cut first, Finish Him! second, Roll Again fills the rest).
    execute(
        &fixture,
        "UPDATE issues SET on_sale_date = '2000-01-01' WHERE id = 300",
    )
    .await;
    let (status, eligible) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(ints(&eligible, "thread_ids").contains(&30), "{eligible}");
    let plan = &eligible["face_plan"];
    assert_eq!(plan["faces"].as_array().expect("faces array").len(), 20);
    assert_eq!(faces_of(plan, "deep_cut").len(), 1, "one Deep Cut");
    assert_eq!(faces_of(plan, "roll_again").len(), 12);
    let finish = faces_of(plan, "finish_him");
    assert_eq!(finish.len(), 1, "at most one Finish Him!");
    assert_eq!(finish[0]["thread_id"], 30);
    assert_eq!(finish[0]["issue_id"], 300, "the exact pair on the die");
    assert_eq!(finish[0]["reason"], "1 issue left");

    // Physical exclusion: snoozing 30 takes it off the physical die even
    // though it remains marked and released, so it cannot win.
    let (status, snoozed) = fixture
        .get("/api/v2/roll/eligible-issue-ids?snoozed=30", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !ints(&snoozed, "thread_ids").contains(&30),
        "a snoozed run is not a physical face: {snoozed}"
    );
    assert!(
        faces_of(&snoozed["face_plan"], "finish_him").is_empty(),
        "an off-die run never wins Finish Him!"
    );
}
