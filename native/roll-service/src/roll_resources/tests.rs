use super::*;
use crate::{db, router, test_support};
use axum::{
    body::{to_bytes, Body},
    http::{HeaderMap, Request, StatusCode},
    Router,
};
use deadpool_postgres::Object;
use serde_json::Value;
use tower::ServiceExt;

/// Private ETag revalidation tests for the two Roll resources.
mod etag_revalidation;

/// The credential epoch both fixture tokens carry.
const STORED_EPOCH: i64 = 1_767_225_600;
const TEST_SECRET: &str = test_support::TEST_JWT_SECRET;

/// Two readers with disjoint libraries, distinct dice and one dangling
/// credential, so every owner-scoped filter has something to exclude.
///
/// The tables come from the canonical Alembic fixture; only rows are seeded
/// here, so a production-only column or constraint difference fails instead
/// of hiding behind an approximation.
const SEED_ROWS: &str = r#"
    INSERT INTO users (id, username, password_changed_at) VALUES
        (1, 'reader-one', to_timestamp({STORED_EPOCH})),
        (2, 'reader-two', to_timestamp({STORED_EPOCH})),
        (3, 'reader-empty', to_timestamp({STORED_EPOCH}));
    INSERT INTO revoked_tokens (user_id, jti, expires_at)
        VALUES (1, 'revoked-jti', NOW() + interval '1 day');
    -- Reader one: six active threads, one completed thread, a d4 die.
    INSERT INTO threads
        (id, user_id, title, issues_remaining, queue_position,
         total_issues, reading_progress, status, is_blocked)
    VALUES
        (10, 1, 'Saga', 3, 1, 12, '25%', 'active', false),
        (20, 1, 'Watchmen', 1, 2, 12, '8%', 'active', false),
        (30, 1, 'Batman', 5, 3, 20, '15%', 'active', false),
        (40, 1, 'Sandman', 2, 4, 10, '20%', 'active', false),
        (50, 1, 'Hellboy', 4, 5, 15, '30%', 'active', false),
        (60, 1, 'Y: The Last Man', 6, 6, 12, '50%', 'active', false),
        (70, 1, 'Finished', 0, 7, 4, '100%', 'completed', false);
    -- Reader two: two active threads, a legacy d50 outcome and one
    -- reader prerequisite that holds the second thread behind the first.
    INSERT INTO threads
        (id, user_id, title, issues_remaining, queue_position,
         total_issues, reading_progress, status, is_blocked)
    VALUES
        (110, 2, 'Bone', 3, 1, 10, '30%', 'active', false),
        (120, 2, 'Lucifer', 5, 2, 11, '45%', 'active', false);
    INSERT INTO issues
        (id, thread_id, position, status, issue_number, created_at)
    VALUES
        (100, 10, 1, 'unread', '1', NOW()),
        (200, 20, 1, 'unread', '1', NOW()),
        (300, 30, 1, 'unread', '1', NOW()),
        (400, 40, 1, 'unread', '1', NOW()),
        (500, 50, 1, 'unread', '1', NOW()),
        (600, 60, 1, 'unread', '1', NOW()),
        (700, 70, 1, 'unread', '1', NOW()),
        (1100, 110, 1, 'unread', '1', NOW()),
        (1200, 120, 1, 'unread', '1', NOW());
    -- The canonical fixture's pointer forward-reference is non-deferrable,
    -- so it is set after the issues exist.
    UPDATE threads SET next_unread_issue_id = id * 10;
    INSERT INTO dependencies
        (created_at, source_issue_id, target_issue_id, origin, provenance)
    VALUES (NOW(), 1100, 1200, 'reader', 'reader approved');
    INSERT INTO events
        (user_id, type, die_after, timestamp)
    VALUES
        (1, 'manual_die', 4, '2026-10-01 09:00:00+00'),
        (2, 'rate', 50, '2026-10-02 09:00:00+00');
    INSERT INTO events
        (user_id, type, selected_thread_id, die, result, issue_id,
         issue_number, timestamp)
    VALUES
        (1, 'roll', 20, 4, 2, 200, '1', '2026-10-05 09:00:00+00'),
        (1, 'roll', 30, 4, 3, 300, '1', '2026-11-01 10:00:00+00');
"#;

struct Fixture {
    state: Arc<AppState>,
    app: Router,
    /// Serializes this test with every other canonical-schema test.
    _db: tokio::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    /// Reset the canonical schema, seed rows and mount the router, or skip
    /// when no disposable PostgreSQL is configured.
    async fn start() -> Option<Self> {
        let state = test_support::test_state(2).await?;
        let guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("seed connection");
        connection
            .batch_execute(&SEED_ROWS.replace("{STORED_EPOCH}", &STORED_EPOCH.to_string()))
            .await
            .expect("seed canonical rows");
        drop(Object::take(connection));
        let app = router(state.clone());
        Some(Self {
            state,
            app,
            _db: guard,
        })
    }

    /// Give one reader an unacted-on offer on `thread_id`.
    async fn seed_pending_offer(&self, user_id: i32, thread_id: i32, issue_id: i32) {
        let connection = db::checkout(&self.state).await.expect("session seed");
        connection
            .execute(
                "INSERT INTO sessions
                    (user_id, start_die, pending_thread_id, pending_issue_id,
                     pending_thread_updated_at)
                 VALUES ($1, 6, $2, $3, NOW())",
                &[&user_id, &thread_id, &issue_id],
            )
            .await
            .expect("seed pending offer");
        drop(Object::take(connection));
    }

    /// Mint an access token the mounted router accepts.
    fn token(&self, username: &str, jti: &str, password_epoch: i64) -> String {
        let claims = crate::auth::dto::Claims::access(username, jti, password_epoch, 15);
        jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(TEST_SECRET.as_bytes()).expect("signing key"),
        )
        .expect("signed access token")
    }

    /// Drive one mounted request and return the status, headers and JSON body.
    async fn get_raw(&self, uri: &str, token: Option<&str>) -> (StatusCode, HeaderMap, Value) {
        let mut builder = Request::builder().method("GET").uri(uri);
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        let response = self
            .app
            .clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, headers, body)
    }

    /// Drive one mounted request and decode its JSON body.
    async fn get(&self, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
        let (status, _, body) = self.get_raw(uri, token).await;
        (status, body)
    }
}

fn ints(body: &Value, field: &str) -> Vec<i32> {
    body[field]
        .as_array()
        .expect("array field")
        .iter()
        .map(|value| value.as_i64().expect("integer element") as i32)
        .collect()
}

fn frontier(thread_id: i32) -> crate::reading_constraints::EligibleFrontier {
    crate::reading_constraints::EligibleFrontier {
        thread_id,
        issue_id: thread_id * 100,
        queue_position: thread_id,
    }
}

#[test]
fn snooze_hints_are_bounded_positive_and_never_invent_a_thread() {
    assert!(parse_snoozed(None).unwrap().is_empty());
    assert!(parse_snoozed(Some("")).unwrap().is_empty());
    assert_eq!(
        parse_snoozed(Some("2, 7,2")).unwrap(),
        HashSet::from([2, 7]),
        "duplicate hints collapse into one exclusion"
    );
    for invalid in ["0", "-1", "abc", "1,x", "1.5"] {
        assert!(
            parse_snoozed(Some(invalid)).is_err(),
            "{invalid} must not become a thread exclusion"
        );
    }
    let too_many = (1..=MAX_TEMPORARY_SNOOZES + 1)
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    assert_eq!(
        parse_snoozed(Some(&too_many)).unwrap_err().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[test]
fn the_reported_pool_is_the_offer_pool() {
    let candidates: Vec<_> = (1..=8).map(frontier).collect();
    let snoozed = HashSet::from([2, 3]);
    let offer = offer_frontiers(&candidates, &snoozed, 4);
    let offer_ids: Vec<i32> = offer.iter().map(|item| item.issue_id).collect();
    // The next eligible ranks fill the two vacant faces.
    assert_eq!(offer_ids, vec![100, 400, 500, 600]);
    assert_eq!(
        offer_ids,
        candidates
            .iter()
            .filter(|item| !snoozed.contains(&item.thread_id))
            .take(4)
            .map(|item| item.issue_id)
            .collect::<Vec<_>>(),
        "the die bound is applied after the snoozes"
    );
}

#[test]
fn each_resource_read_is_one_statement_including_authentication() {
    for statement in [die_statement(), eligible_statement()] {
        assert!(
            !statement.trim_end().trim_end_matches(';').contains(';'),
            "one resource read must issue one statement"
        );
        assert!(statement.contains("revoked_tokens"));
        assert!(statement.contains("(SELECT user_id FROM me)"));
    }
    assert!(die_statement().contains("'roll'"));
    // Committed state only: the eligible read never resolves a session
    // or a pending offer to preview the next reroll (#6029).
    assert!(!eligible_statement().contains("sessions"));
}

#[test]
fn session_resolution_has_one_definition() {
    let body = crate::reading_session::session_resolution_body("$1", "$2", "$3");
    assert!(body.contains("s.user_id = $1"));
    assert!(body.contains("to_timestamp($2)"));
    assert!(body.contains("make_interval(hours => $3)"));
    assert!(
        !body.contains('{'),
        "every placeholder must be filled from the one template"
    );
    assert_eq!(
        body.matches("s.pending_thread_id IS NOT NULL").count(),
        3,
        "the activity expression appears in the filter and the ordering, \
         plus the pending-first ordering key"
    );
}

#[tokio::test]
async fn die_state_and_eligible_ids_are_the_same_faces_the_offer_can_pick() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);

    let (status, die) = fixture.get("/api/v2/roll/die-state", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(die["die"], 4);
    assert_eq!(die["default_die"], 6);
    assert_eq!(ints(&die, "ladder"), vec![2, 4, 6, 8, 10, 12, 20]);
    assert_eq!(die["last_roll"]["thread_id"], 30);
    assert_eq!(die["last_roll"]["issue_id"], 300);
    assert_eq!(die["last_roll"]["issue_number"], "1");
    assert_eq!(die["last_roll"]["result"], 3);
    assert_eq!(die["last_roll"]["die"], 4);
    assert_eq!(die["last_roll"]["rolled_at"], "2026-11-01T10:00:00.000Z");

    // The offer's own pool for the same reader, die and browser snoozes.
    let user = crate::auth::AuthenticatedUser::for_test(1);
    let snoozed = HashSet::from([20, 30]);
    let validated = option_inputs::load_option_inputs(&fixture.state, user)
        .await
        .unwrap();
    let offer = offer_frontiers(
        &validated.eligible_frontiers().unwrap(),
        &snoozed,
        die["die"].as_i64().unwrap() as i32,
    );
    let expected_ids: Vec<i32> = offer.iter().map(|item| item.issue_id).collect();
    let expected_threads: Vec<i32> = offer.iter().map(|item| item.thread_id).collect();

    let (status, eligible) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(eligible["die"], 4);
    assert_eq!(eligible["pool_reason"], "ready");
    assert_eq!(eligible["graph_status"], "ok");
    assert_eq!(ints(&eligible, "issue_ids"), vec![100, 200, 300, 400]);
    assert_eq!(ints(&eligible, "thread_ids"), vec![10, 20, 30, 40]);
    let plan = &eligible["face_plan"];
    assert_eq!(plan["die"], 4);
    assert_eq!(plan["comic_count"], 4);
    assert_eq!(plan["requires_roll"], true);
    assert_eq!(
        ints(plan, "resolving_faces"),
        vec![1, 2, 3, 4],
        "a full d4 has no vacancies"
    );
    let faces = plan["faces"].as_array().expect("faces array");
    assert_eq!(faces.len(), 4);
    for (index, face) in faces.iter().enumerate() {
        assert_eq!(face["number"], index + 1);
        assert_eq!(face["kind"], "comic");
        assert_eq!(face["thread_id"], (index as i64 + 1) * 10);
        assert_eq!(face["issue_id"], (index as i64 + 1) * 100);
    }

    let (status, snoozed_eligible) = fixture
        .get(
            "/api/v2/roll/eligible-issue-ids?snoozed=20,30",
            Some(&token),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        ints(&snoozed_eligible, "issue_ids"),
        expected_ids,
        "the reported pool is the offer pool for the same browser snoozes"
    );
    assert_eq!(ints(&snoozed_eligible, "thread_ids"), expected_threads);
    assert_eq!(
        ints(&snoozed_eligible["face_plan"], "resolving_faces"),
        vec![1, 2, 3, 4]
    );
    let faces = snoozed_eligible["face_plan"]["faces"]
        .as_array()
        .expect("faces array");
    assert_eq!(
        faces
            .iter()
            .map(|face| face["thread_id"].as_i64().unwrap() as i32)
            .collect::<Vec<_>>(),
        expected_threads,
        "the face plan keeps the same ordered pool as the existing arrays"
    );
    // The next two eligible series replace the snoozed faces.
    assert_eq!(
        ints(&snoozed_eligible, "issue_ids"),
        vec![100, 400, 500, 600]
    );
    assert_eq!(ints(&snoozed_eligible, "thread_ids"), vec![10, 40, 50, 60]);

    // A pool that is empty only because every eligible thread was
    // browser-snoozed still reports `ready`, from the candidates before
    // the snoozes, so the frontend snoozed copy owns that explanation
    // rather than a blocked/completed empty-pool message.
    let (status, all_snoozed) = fixture
        .get(
            "/api/v2/roll/eligible-issue-ids?snoozed=10,20,30,40,50,60",
            Some(&token),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(ints(&all_snoozed, "issue_ids").is_empty());
    assert_eq!(all_snoozed["pool_reason"], "ready");
}

#[tokio::test]
async fn a_pending_offer_stays_in_the_committed_pool_and_never_previews_a_reroll() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    // The reader has an unacted-on offer on the first queue entry.
    fixture.seed_pending_offer(1, 10, 100).await;

    let (status, eligible) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    // #6029: the committed d4 window, pending thread included. A preview of
    // the next reroll (d6 without thread 10) is not committed state.
    assert_eq!(eligible["die"], 4, "the committed die bounds the pool");
    assert_eq!(eligible["pool_reason"], "ready");
    assert_eq!(ints(&eligible, "thread_ids"), vec![10, 20, 30, 40]);
    assert_eq!(ints(&eligible, "issue_ids"), vec![100, 200, 300, 400]);

    // Browser snoozes replenish the committed window.
    let (status, snoozed) = fixture
        .get("/api/v2/roll/eligible-issue-ids?snoozed=20", Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ints(&snoozed, "thread_ids"), vec![10, 30, 40, 50]);

    // Both resources agree on the committed die.
    let (status, die) = fixture.get("/api/v2/roll/die-state", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(die["die"], 4);
}

#[tokio::test]
async fn empty_library_reports_no_series_at_eligible_ids() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-empty", "reader-empty-jti", STORED_EPOCH);

    let issued = ELIGIBLE_STATEMENTS_ISSUED.load(Ordering::Relaxed);
    let (status, eligible) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&token))
        .await;
    assert_eq!(
        ELIGIBLE_STATEMENTS_ISSUED.load(Ordering::Relaxed) - issued,
        1,
        "graph health must ride the one eligible statement, not a second read"
    );
    assert_eq!(status, StatusCode::OK);
    assert!(ints(&eligible, "issue_ids").is_empty());
    assert!(ints(&eligible, "thread_ids").is_empty());
    assert_eq!(eligible["face_plan"]["comic_count"], 0);
    assert!(eligible["face_plan"]["faces"]
        .as_array()
        .expect("faces array")
        .is_empty());
    assert_eq!(eligible["graph_status"], "ok");
    assert_eq!(
        eligible["pool_reason"], "no_series",
        "a reader with no series must explain the empty pool, not claim ready"
    );
}

#[tokio::test]
async fn two_readers_never_see_the_other_readers_die_threads_or_rolls() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let one = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let two = fixture.token("reader-two", "reader-two-jti", STORED_EPOCH);

    let (status, die_one) = fixture.get("/api/v2/roll/die-state", Some(&one)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(die_one["die"], 4);

    let (status, die_two) = fixture.get("/api/v2/roll/die-state", Some(&two)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        die_two["die"], 20,
        "a legacy d50 outcome projects to the approved d20"
    );
    assert!(die_two["last_roll"].is_null());

    let (status, eligible_one) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&one))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ints(&eligible_one, "thread_ids"), vec![10, 20, 30, 40]);

    let (status, eligible_two) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&two))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        ints(&eligible_two, "issue_ids"),
        vec![1100],
        "the reader prerequisite holds thread 120 behind issue 1100"
    );
    assert_eq!(ints(&eligible_two, "thread_ids"), vec![110]);
    assert!(!ints(&eligible_two, "thread_ids").contains(&70));
    // One comic is Read Now: the plan has exactly one face and no vacancies.
    assert_eq!(eligible_two["face_plan"]["comic_count"], 1);
    assert_eq!(eligible_two["face_plan"]["requires_roll"], false);
    assert_eq!(
        eligible_two["face_plan"]["faces"]
            .as_array()
            .expect("faces array")
            .len(),
        1
    );
}

#[tokio::test]
async fn a_rejected_credential_never_reaches_an_owner_scoped_row() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let (status, _) = fixture.get("/api/v2/roll/die-state", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let unknown = fixture.token("reader-unknown", "unknown-jti", STORED_EPOCH);
    let (status, _) = fixture.get("/api/v2/roll/die-state", Some(&unknown)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let revoked = fixture.token("reader-one", "revoked-jti", STORED_EPOCH);
    let (status, _) = fixture.get("/api/v2/roll/die-state", Some(&revoked)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let stale = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH - 1);
    let (status, _) = fixture.get("/api/v2/roll/die-state", Some(&stale)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let stale = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH - 1);
    let (status, _) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&stale))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let malformed = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let (status, _) = fixture
        .get(
            "/api/v2/roll/eligible-issue-ids?snoozed=abc",
            Some(&malformed),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
