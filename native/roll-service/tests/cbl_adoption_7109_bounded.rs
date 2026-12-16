#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #7109: a large reading-order adoption commit (234 entries
//! across 17 series, the Green Lantern shape from the report) must complete
//! in one transaction — receipt, canonical list membership and the shared
//! definition link all present — instead of dying at the ingress deadline
//! with nothing stored.
//!
//! The statement-count budget itself is asserted in-crate (observing
//! `DbExec` calls is not possible through the router); the whole-transaction
//! budget is additionally enforced here by counting driver commands from
//! `START TRANSACTION` through `COMMIT` on the real router path. This test
//! proves the end-to-end HTTP path finishes well inside the 10 s server
//! deadline that produced the reported 10,008 ms 503; the production
//! deadline is unchanged.
//!
//! The reader's owned library is populated before the commit (300 unrelated
//! owned issues plus one owned issue per source series at the entries' first
//! number), so title/number fallback matching probes a real index — candidate
//! hits resolve through it and the 300 rows are never scanned per entry.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tower::ServiceExt;

const SOURCE_LIST_ID: i32 = 710_901;
const ENTRY_COUNT: i32 = 234;
const SERIES_COUNT: i32 = 17;
/// Generous debug-profile bound: the whole commit (creation path, the most
/// expensive shape) must finish far inside the 10 s ingress deadline.
const COMMIT_BUDGET: Duration = Duration::from_secs(10);

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn post_commit_to(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    list_id: i32,
    payload: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(format!("/api/v2/reading-lists/{list_id}/adoption-commits"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload.to_string()))
        .unwrap();
    send(state, request).await
}

async fn post_commit(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    payload: Value,
) -> (StatusCode, Value) {
    post_commit_to(state, token, csrf, SOURCE_LIST_ID, payload).await
}

async fn seed_large_source(state: &Arc<AppState>) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES ({SOURCE_LIST_ID}, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES ({SOURCE_LIST_ID}, {SOURCE_LIST_ID}, 'DC/Green Lantern/Green Lantern.cbl',
           'Green Lantern by Geoff Johns', {ENTRY_COUNT}, 'h-7109', 'rev-7109', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 7109000 + n, 'comicvine', 'issue', format('7109-issue-%s', n), '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, {last}) AS n;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        SELECT 7108000 + n, {SOURCE_LIST_ID}, n,
           format('Green Lantern Series %s', n % {SERIES_COUNT}),
           (n / {SERIES_COUNT})::text, 2005, 2005, 7109000 + n, NOW()
        FROM generate_series(0, {last}) AS n;
        "#,
        last = ENTRY_COUNT - 1,
    ))
    .await
    .expect("seed large CBL source");
}

/// Populate the reader's owned library at the counting test's scale: 300
/// unrelated owned issues (fallback probes must miss through the index, not
/// scan them per entry) plus one owned issue in each source series thread at
/// issue number 0 (the first entry of every series must resolve through the
/// title/number fallback index instead of being created again).
async fn seed_populated_owned_library(state: &Arc<AppState>, user_id: i32) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199001,{user_id},'Unrelated Library',300,9,'active',300,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        SELECT 7199100+n,7199001,(8000+n)::text,'unread',NOW(),n FROM generate_series(1,300) n;
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        SELECT 7199200+s,{user_id},format('Green Lantern Series %s',s),1,9,'active',1,'not_started',NOW()
        FROM generate_series(0,{last_series}) s;
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        SELECT 7199500+s,7199200+s,'0','unread',NOW(),1 FROM generate_series(0,{last_series}) s;
        "#,
        last_series = SERIES_COUNT - 1,
    ))
    .await
    .expect("seed populated owned library");
}

/// #7109: the 234-entry adoption commits atomically — full receipt replay,
/// canonical membership for every entry, one shared-definition link — and
/// finishes inside the default ingress deadline.
#[tokio::test]
async fn adoption_commit_234_entries_across_17_series_completes_with_receipt_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-large").await;
    seed_large_source(&state).await;
    seed_populated_owned_library(&state, user_id).await;

    // The fallback index the commit resolves against is genuinely populated:
    // 300 unrelated owned issues plus one per source series.
    let conn = db::checkout(&state).await.expect("library connection");
    let owned_before: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM issues i \
             JOIN threads t ON t.id = i.thread_id WHERE t.user_id = $1",
            &[&user_id],
        )
        .await
        .expect("owned count before commit")
        .get(0);
    assert_eq!(owned_before, 300 + SERIES_COUNT as i64);

    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109",
        "revision_sha": "rev-7109",
        "idempotency_key": "7109-green-lantern-234"
    });

    // Bounded by timeout rather than a wall-clock assertion (deterministic):
    // the commit must finish well inside the 10 s ingress deadline.
    let (status, body) = tokio::time::timeout(
        COMMIT_BUDGET,
        post_commit(&state, &token, &csrf, payload.clone()),
    )
    .await
    .expect("234-entry adoption exceeded its completion budget");
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    let created = body["created_positions"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    let reused = body["reused_positions"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    assert_eq!(
        created + reused,
        ENTRY_COUNT as usize,
        "every entry committed exactly once: {body}"
    );
    // The populated library is actually matched, not just present: the first
    // entry of each of the 17 series (issue number 0) resolves to the seeded
    // owned issue through title/number fallback instead of being created.
    assert_eq!(
        reused, SERIES_COUNT as usize,
        "fallback matches must reuse the seeded owned issues: {body}"
    );
    assert_eq!(body["unresolved_positions"], json!([]), "{body}");
    assert_eq!(body["excluded_positions"], json!([]), "{body}");

    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    let entry_count: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("entry count")
        .get(0);
    assert_eq!(entry_count, ENTRY_COUNT as i64);

    // The durable receipt is what a lost response replays; its absence was
    // the reported symptom ("no receipt or source link was found").
    let receipt: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM cbl_adoption_receipts WHERE cbl_source_list_id = $1",
            &[&SOURCE_LIST_ID],
        )
        .await
        .expect("receipt count")
        .get(0);
    assert_eq!(
        receipt, 1,
        "adoption must store its receipt in the commit tx"
    );

    let shared_link: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1",
            &[&list_id],
        )
        .await
        .expect("shared definition link count")
        .get(0);
    assert_eq!(shared_link, 1, "shared-definition integration must finish");

    // An exact retry replays the stored receipt byte-for-byte instead of
    // re-running (or failing on) the adoption.
    let (replay_status, replay_body) = post_commit(&state, &token, &csrf, payload).await;
    assert_eq!(
        replay_status,
        StatusCode::CREATED,
        "{replay_status} {replay_body}"
    );
    assert_eq!(replay_body, body, "receipt replay must be identical");
}

/// Counts driver commands on this test's current-thread runtime from
/// `START TRANSACTION` through `COMMIT` (the same recorder shape the
/// membership suite uses, duplicated here because that fixture is private
/// to its own test binary). Bound parameter values are never formatted.
mod transaction_budget {
    use std::{cell::Cell, future::Future, sync::Once};

    #[derive(Clone, Copy, Debug)]
    enum Phase {
        AwaitingStart,
        Counting(usize),
        Committed(usize),
    }

    thread_local! { static PHASE: Cell<Option<Phase>> = const { Cell::new(None) }; }
    struct Recorder;

    impl log::Log for Recorder {
        fn enabled(&self, meta: &log::Metadata<'_>) -> bool {
            meta.level() == log::Level::Debug
                && matches!(
                    meta.target(),
                    "tokio_postgres::query" | "tokio_postgres::simple_query"
                )
                && PHASE.get().is_some()
        }

        fn log(&self, record: &log::Record<'_>) {
            if !self.enabled(record.metadata()) {
                return;
            }
            let Some(phase) = PHASE.get() else { return };
            if record.target() == "tokio_postgres::query" {
                // Never format the event: it includes bound values.
                if let Phase::Counting(n) = phase {
                    PHASE.set(Some(Phase::Counting(n + 1)));
                }
                return;
            }
            match (phase, record.args().to_string().as_str()) {
                (Phase::AwaitingStart, "executing statement batch: START TRANSACTION") => {
                    PHASE.set(Some(Phase::Counting(1)));
                }
                (Phase::Counting(n), "executing statement batch: COMMIT") => {
                    PHASE.set(Some(Phase::Committed(n + 1)));
                }
                (Phase::Counting(_), _) => {
                    panic!("unexpected simple query inside adoption transaction")
                }
                (Phase::Committed(_), "executing statement batch: START TRANSACTION") => {
                    panic!("unexpected second adoption transaction");
                }
                _ => {}
            }
        }

        fn flush(&self) {}
    }

    pub async fn check_counted<F: Future>(request: F) -> (F::Output, usize) {
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            log::set_logger(&Recorder).expect("install test command recorder");
            log::set_max_level(log::LevelFilter::Debug);
        });
        assert!(PHASE.replace(Some(Phase::AwaitingStart)).is_none());
        let response = request.await;
        let phase = PHASE.replace(None);
        let Some(Phase::Committed(commands)) = phase else {
            panic!("adoption did not commit a recorded transaction: {phase:?}");
        };
        assert!(
            commands >= 10,
            "driver recorder observed only {commands} commands"
        );
        (response, commands)
    }
}

const COMMIT_BUDGET_COMMANDS: usize =
    comicpile_roll_service::issue_identity::ADOPTION_COMMIT_MAX_STATEMENTS;

/// #7109: the populated-library commit at 234 entries must stay inside the
/// measured whole-transaction budget (#7121 recorded 36 commands on the
/// empty-library shape; the populated shape adds fallback/guard reads and
/// must not fan out per entry). The budget constant is the product budget
/// asserted in-crate, so this HTTP path and the in-crate counters cannot
/// drift apart.
#[tokio::test]
async fn adoption_commit_234_populated_library_stays_within_whole_transaction_budget_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-budget").await;
    seed_large_source(&state).await;
    seed_populated_owned_library(&state, user_id).await;
    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109",
        "revision_sha": "rev-7109",
        "idempotency_key": "7109-budget-234"
    });
    let ((status, body), commands) =
        transaction_budget::check_counted(post_commit(&state, &token, &csrf, payload)).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert!(
        commands <= COMMIT_BUDGET_COMMANDS,
        "populated 234-entry adoption sent {commands} SQL commands; expected at most {COMMIT_BUDGET_COMMANDS}"
    );
    eprintln!("7109 whole-transaction: populated 234 commands={commands}");
}

/// #7109: a reader with a collection-volume exclusion exercises the full
/// guard-expansion statement path inside the commit transaction. The
/// excluded volume's entries must be excluded (never materialized), the
/// remaining entries commit in one transaction, and the whole transaction
/// stays inside the measured budget.
#[tokio::test]
async fn adoption_commit_with_volume_exclusion_excludes_and_stays_bounded_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-excluded").await;
    let conn = db::checkout(&state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (710902, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109x', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (710902, 710902, 'DC/Excluded/Excluded.cbl',
           'Excluded Volume', 234, 'h-7109x', 'rev-7109x', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (7109201, 'comicvine', 'series', '4050-7109', '{{"name":"Excluded Volume"}}'::json, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 7109210 + n, 'comicvine', 'issue', format('7109x-issue-%s', n), '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, {last}) AS n;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        SELECT 7109100 + n, 710902, n,
           format('Excluded Series %s', n % {SERIES_COUNT}),
           (n / {SERIES_COUNT})::text, 2005, 2005, 7109210 + n, 7109201, NOW()
        FROM generate_series(0, {last}) AS n;
        INSERT INTO collection_exclusions
          (id, user_id, provider, external_volume_id, created_at)
        VALUES (7109301, {user_id}, 'comicvine', '4050-7109', NOW());
        "#,
        last = ENTRY_COUNT - 1,
    ))
    .await
    .expect("seed excluded source");
    drop(conn);
    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109x",
        "revision_sha": "rev-7109x",
        "idempotency_key": "7109-excluded-234"
    });
    let ((status, body), commands) =
        transaction_budget::check_counted(post_commit_to(&state, &token, &csrf, 710_902, payload))
            .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert_eq!(
        body["excluded_positions"].as_array().map(Vec::len),
        Some(ENTRY_COUNT as usize),
        "every entry of the excluded volume must be excluded: {body}"
    );
    assert_eq!(body["created_positions"], json!([]), "{body}");
    assert_eq!(body["reused_positions"], json!([]), "{body}");
    assert!(
        commands <= COMMIT_BUDGET_COMMANDS,
        "excluded 234-entry adoption sent {commands} SQL commands; expected at most {COMMIT_BUDGET_COMMANDS}"
    );
    eprintln!("7109 whole-transaction: excluded 234 commands={commands}");
    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    let members: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("member count")
        .get(0);
    assert_eq!(members, 0, "excluded volume must create no membership");
    let threads: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM threads WHERE user_id = $1 AND title LIKE 'CBL: Excluded Series %'",
            &[&user_id],
        )
        .await
        .expect("thread count")
        .get(0);
    assert_eq!(threads, 0, "excluded volume must create no threads");
}

/// #7109: two distinct volumes sharing one series name must stay distinct.
/// The reader owns the 2007 volume confirmed to its ComicVine series; the
/// source carries the 2013 volume (a different confirmed series) at the
/// same title and issue numbers. The confirmed-series guard must refuse
/// the title/number fallback, adoption creates the 2013 volume rather than
/// reusing the 2007 volume's issues, and neither volume gains the other's
/// issues. (A yearless entry with no confirmed series is deliberately
/// ambiguous only when both volumes are owned; see the unit tests.)
#[tokio::test]
async fn adoption_same_name_distinct_volumes_stay_distinct_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-volumes").await;
    let conn = db::checkout(&state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (710903, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109v', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (710903, 710903, 'DC/Nova/Nova.cbl',
           'Nova 2013', 5, 'h-7109v', 'rev-7109v', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (7109406, 'comicvine', 'series', '4050-7109007', '{{}}'::json, NOW(), NOW()),
          (7109407, 'comicvine', 'series', '4050-7109013', '{{}}'::json, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 7109400 + n, 'comicvine', 'issue', format('7109v-issue-%s', n), '{{}}'::json, NOW(), NOW()
        FROM generate_series(1, 5) AS n;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        SELECT 7109350 + n, 710903, n - 1, 'Nova', n::text, 2013, 2013, 7109400 + n, 7109407, NOW()
        FROM generate_series(1, 5) AS n;
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199301,{user_id},'Nova (2007)',5,1,'active',5,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        SELECT 7199310+n,7199301,n::text,'unread',NOW(),n FROM generate_series(1,5) n;
        INSERT INTO thread_external_series_mappings
          (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (7199301, 7109406, 'confirmed', 'test', NOW(), NOW());
        "#
    ))
    .await
    .expect("seed volumes source");
    drop(conn);
    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109v",
        "revision_sha": "rev-7109v",
        "idempotency_key": "7109-volumes"
    });
    let (status, body) = post_commit_to(&state, &token, &csrf, 710_903, payload).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert_eq!(
        body["created_positions"].as_array().map(Vec::len),
        Some(5),
        "the 2013 volume must be created, not merged into 2007: {body}"
    );
    assert_eq!(body["reused_positions"], json!([]), "{body}");
    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    let owned_2007: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM issues WHERE thread_id = 7199301",
            &[],
        )
        .await
        .expect("2007 issue count")
        .get(0);
    assert_eq!(owned_2007, 5, "2007 volume must be untouched");
    let members: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries e \
             JOIN issues i ON i.id = e.issue_id WHERE e.list_id = $1 AND i.thread_id = 7199301",
            &[&list_id],
        )
        .await
        .expect("foreign membership")
        .get(0);
    assert_eq!(members, 0, "2013 adoption must not adopt 2007 issues");
    let new_threads: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM threads WHERE user_id = $1 \
             AND title LIKE 'CBL: Nova %' AND id <> 7199301",
            &[&user_id],
        )
        .await
        .expect("new volume threads")
        .get(0);
    assert_eq!(new_threads, 1, "exactly one new volume thread");
}

/// #7109: unusual numbers (0, fractions, annuals, specials) round-trip
/// through one adoption in natural seating order, repeated source
/// occurrences share one issue, and the Queue/Roll card projection sees
/// every adopted issue exactly once.
#[tokio::test]
async fn adoption_unusual_numbers_and_annuals_seat_and_project_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-numbers").await;
    let conn = db::checkout(&state).await.expect("seed connection");
    conn.batch_execute(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (710904, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109n', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (710904, 710904, 'DC/Odd/Odd.cbl',
           'Odd Numbers', 8, 'h-7109n', 'rev-7109n', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (7109501, 'comicvine', 'issue', '7109n-0', '{"primary_image":"https://example.test/cover-0.jpg"}'::json, NOW(), NOW()),
          (7109502, 'comicvine', 'issue', '7109n-half', '{"primary_image":"https://example.test/cover-half.jpg"}'::json, NOW(), NOW()),
          (7109503, 'comicvine', 'issue', '7109n-1', '{"primary_image":"https://example.test/cover-1.jpg"}'::json, NOW(), NOW()),
          (7109504, 'comicvine', 'issue', '7109n-2', '{"primary_image":"https://example.test/cover-2.jpg"}'::json, NOW(), NOW()),
          (7109505, 'comicvine', 'issue', '7109n-annual', '{"primary_image":"https://example.test/cover-annual.jpg"}'::json, NOW(), NOW()),
          (7109506, 'comicvine', 'issue', '7109n-special', '{"primary_image":"https://example.test/cover-special.jpg"}'::json, NOW(), NOW()),
          (7109507, 'comicvine', 'issue', '7109n-10', '{"primary_image":"https://example.test/cover-10.jpg"}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        VALUES
          (7109601, 710904, 0, 'Odd Series', '0', 2020, 2020, 7109501, NOW()),
          (7109602, 710904, 1, 'Odd Series', '1/2', 2020, 2020, 7109502, NOW()),
          (7109603, 710904, 2, 'Odd Series', '1', 2020, 2020, 7109503, NOW()),
          (7109604, 710904, 3, 'Odd Series', '2', 2020, 2020, 7109504, NOW()),
          (7109605, 710904, 4, 'Odd Series', 'Annual 1', 2020, 2020, 7109505, NOW()),
          (7109606, 710904, 5, 'Odd Series', 'Special 0', 2020, 2020, 7109506, NOW()),
          (7109607, 710904, 6, 'Odd Series', '10', 2020, 2020, 7109507, NOW()),
          (7109608, 710904, 7, 'Odd Series', '1', 2020, 2020, 7109503, NOW());
        "#,
    )
    .await
    .expect("seed odd-numbers source");
    drop(conn);
    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109n",
        "revision_sha": "rev-7109n",
        "idempotency_key": "7109-numbers"
    });
    let (status, body) = post_commit_to(&state, &token, &csrf, 710_904, payload).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    let created = body["created_positions"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    let reused = body["reused_positions"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    assert_eq!(created + reused, 8, "every entry committed once: {body}");
    assert_eq!(created, 7, "seven distinct numbers created: {body}");
    assert_eq!(reused, 1, "the repeated occurrence reuses #1: {body}");
    assert_eq!(body["unresolved_positions"], json!([]), "{body}");
    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    // Membership is duplicate-free by issue and each number seats once.
    let distinct: i64 = conn
        .query_one(
            "SELECT count(DISTINCT issue_id)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("distinct members")
        .get(0);
    assert_eq!(distinct, 7);
    let seated: Vec<String> = conn
        .query(
            "SELECT issue_number FROM issues i \
             JOIN custom_cbl_entries e ON e.issue_id = i.id \
             WHERE e.list_id = $1 ORDER BY i.position, i.id",
            &[&list_id],
        )
        .await
        .expect("seated numbers")
        .into_iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    assert_eq!(
        seated,
        vec!["0", "1/2", "1", "2", "10", "Annual 1", "Special 0"],
        "natural seating keeps ordinary numbers numeric; 1/2 seats before #1 (first greater ordinary key rule) and specials keep source order"
    );
    // Queue + Roll projections: the adopted thread is queued once and the
    // card batch (the Roll/candidate surface) projects every adopted issue
    // with its stored cover and no duplicates.
    let queued: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM threads WHERE user_id = $1 \
             AND title = 'CBL: Odd Series (2020)' AND queue_position >= 1 AND status = 'active'",
            &[&user_id],
        )
        .await
        .expect("queued threads")
        .get(0);
    assert_eq!(queued, 1);
    let adopted_ids: Vec<i32> = conn
        .query(
            "SELECT e.issue_id FROM custom_cbl_entries e WHERE e.list_id = $1 ORDER BY e.position",
            &[&list_id],
        )
        .await
        .expect("adopted ids")
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    drop(conn);
    let cards_request = Request::builder()
        .method("POST")
        .uri("/api/v2/issues/cards")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", &csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"issue_ids": adopted_ids}).to_string()))
        .unwrap();
    let (card_status, cards) = send(&state, cards_request).await;
    assert_eq!(card_status, StatusCode::OK, "{card_status} {cards}");
    let items = cards["items"].as_array().expect("card items");
    assert_eq!(items.len(), 7, "{cards}");
    let card_numbers: Vec<&str> = items
        .iter()
        .map(|item| item["issue_number"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        card_numbers,
        vec!["0", "1/2", "1", "2", "Annual 1", "Special 0", "10"],
        "cards project adopted issues in request order: {cards}"
    );
    for item in items {
        assert!(
            item["cover_image_url"].is_string(),
            "stored cover must project without a detail visit: {item}"
        );
    }
}

/// #7109: an unconfirmed sibling entry at an already-confirmed number,
/// both entries targeting the reader's one confirmed series thread, is
/// reported `unresolved` at commit (never silently dropped, never
/// duplicated), while its confirmed sibling commits; a later exact retry
/// replays the same outcome byte-for-byte. Without the shared series
/// mapping the sibling would target a fresh `CBL:` thread instead, which
/// is the distinct-volume shape covered above.
#[tokio::test]
async fn adoption_unresolved_conflict_sibling_reported_and_replays_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-unresolved").await;
    let conn = db::checkout(&state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (710905, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109u', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (710905, 710905, 'DC/Conflict/Conflict.cbl',
           'Conflict Volume', 4, 'h-7109u', 'rev-7109u', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (7109701, 'comicvine', 'issue', '7109u-a1', '{{}}'::json, NOW(), NOW()),
          (7109702, 'comicvine', 'issue', '7109u-b1', '{{}}'::json, NOW(), NOW()),
          (7109703, 'comicvine', 'issue', '7109u-a2', '{{}}'::json, NOW(), NOW()),
          (7109704, 'comicvine', 'series', '4050-7109u', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (7109801, 710905, 0, 'Conflict Series', '1', 2020, 2020, 7109701, 7109704, NOW()),
          (7109802, 710905, 1, 'Conflict Series', '1', 2020, 2020, 7109702, 7109704, NOW()),
          (7109803, 710905, 2, 'Conflict Series', '2', 2020, 2020, 7109703, 7109704, NOW()),
          (7109804, 710905, 3, 'Conflict Series', '2', 2020, 2020, 7109703, 7109704, NOW());
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199401,{user_id},'Conflict Series',2,1,'active',2,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199411,7199401,'1','unread',NOW(),1),
               (7199412,7199401,'2','unread',NOW(),2);
        INSERT INTO thread_external_series_mappings
          (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (7199401, 7109704, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES (7199411, 7109701, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()),
               (7199412, 7109703, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        "#
    ))
    .await
    .expect("seed conflict source");
    drop(conn);
    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109u",
        "revision_sha": "rev-7109u",
        "idempotency_key": "7109-unresolved"
    });
    let (status, body) = post_commit_to(&state, &token, &csrf, 710_905, payload.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert_eq!(body["reused_positions"], json!([0, 2, 3]), "{body}");
    assert_eq!(body["created_positions"], json!([]), "{body}");
    assert_eq!(
        body["unresolved_positions"],
        json!([1]),
        "the unconfirmed sibling at a confirmed number must be unresolved: {body}"
    );
    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    let members: i64 = conn
        .query_one(
            "SELECT count(DISTINCT issue_id)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("distinct members")
        .get(0);
    assert_eq!(members, 2, "one membership per adopted issue");
    drop(conn);
    let (replay_status, replay_body) =
        post_commit_to(&state, &token, &csrf, 710_905, payload).await;
    assert_eq!(
        replay_status,
        StatusCode::CREATED,
        "{replay_status} {replay_body}"
    );
    assert_eq!(replay_body, body, "receipt replay must be identical");
}

/// #7109: two concurrent adoptions of the same source by the same reader
/// (one plain add, one racing add) must produce exactly one committed
/// adoption: the loser observes the durable source link and fails with the
/// already-adopted conflict instead of duplicating membership. The
/// per-reader queue lock serializes the writers, so no deadlock is
/// possible and no partial rows survive.
#[tokio::test]
async fn adoption_concurrent_same_reader_adds_commit_once_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, _user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-race").await;
    seed_large_source(&state).await;
    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109",
        "revision_sha": "rev-7109",
        "idempotency_key": "7109-race-a"
    });
    let first = post_commit(&state, &token, &csrf, payload.clone());
    let second_payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109",
        "revision_sha": "rev-7109",
        "idempotency_key": "7109-race-b"
    });
    let second = post_commit(&state, &token, &csrf, second_payload);
    let ((first_status, first_body), (second_status, second_body)) = tokio::join!(first, second);
    let statuses = [first_status, second_status];
    assert!(
        statuses.contains(&StatusCode::CREATED),
        "exactly one racing add must commit: {first_status} {first_body} / {second_status} {second_body}"
    );
    let loser_body = if first_status == StatusCode::CREATED {
        &second_body
    } else {
        &first_body
    };
    assert_eq!(
        loser_body["detail"]["code"], "already_adopted",
        "the losing add must fail closed as already adopted: {loser_body}"
    );
    let winner_body = if first_status == StatusCode::CREATED {
        &first_body
    } else {
        &second_body
    };
    let list_id = winner_body["custom_cbl_list_id"]
        .as_i64()
        .expect("winner list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    let receipts: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM cbl_adoption_receipts WHERE cbl_source_list_id = $1",
            &[&SOURCE_LIST_ID],
        )
        .await
        .expect("receipt count")
        .get(0);
    assert_eq!(receipts, 1, "exactly one receipt may commit");
    let entries: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("entry count")
        .get(0);
    assert_eq!(entries, ENTRY_COUNT as i64, "no duplicated membership");
}
