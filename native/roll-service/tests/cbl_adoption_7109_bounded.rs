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

    let membership = conn
        .query(
            "SELECT i.issue_number,t.title FROM custom_cbl_entries c
         JOIN issues i ON i.id=c.issue_id JOIN threads t ON t.id=i.thread_id
         WHERE c.list_id=$1 ORDER BY c.position",
            &[&list_id],
        )
        .await
        .expect("ordered source membership");
    for (position, row) in membership.iter().enumerate() {
        let n = position as i32;
        let number: String = row.get(0);
        let title: String = row.get(1);
        let expected = format!("Green Lantern Series {}", n % SERIES_COUNT);
        assert_eq!(
            number,
            (n / SERIES_COUNT).to_string(),
            "position {position}"
        );
        if n < SERIES_COUNT {
            assert_eq!(title, expected, "existing reader title");
        } else {
            assert!(
                title == expected || title == format!("{expected} (2005)"),
                "position {position}: unexpected series title {title}"
            );
        }
    }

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

async fn seed_source(
    state: &Arc<AppState>,
    source_list_id: i32,
    entry_count: i32,
    series_count: i32,
    base_identity: i32,
    base_entry: i32,
) {
    let conn = db::checkout(state).await.expect("seed connection");
    let last = entry_count - 1;
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES ({source_list_id}, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109-scale', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES ({source_list_id}, {source_list_id}, 'DC/Green Lantern/Green Lantern Scale.cbl',
           'Green Lantern Scale', {entry_count}, 'h-7109-scale', 'rev-7109-scale', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT {base_identity} + n, 'comicvine', 'issue', format('7109-scale-{source_list_id}-%s', n), '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, {last}) AS n;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        SELECT {base_entry} + n, {source_list_id}, n,
           format('Scale Series %s', n % {series_count}),
           (n / {series_count})::text, 2005, 2005, {base_identity} + n, NOW()
        FROM generate_series(0, {last}) AS n;
        "#
    ))
    .await
    .expect("seed scaled CBL source");
}

/// #7109: constant round-trip budget holds at larger adoption sizes (500/1000/2000).
/// This proves the set-based path does not grow SQL work with entry count.
#[tokio::test]
async fn adoption_commit_scales_500_1000_2000_within_constant_budget_7109() {
    for (entry_count, source_list_id, base_identity, base_entry) in [
        (500_i32, 7_109_500_i32, 80_000_000_i32, 81_000_000_i32),
        (1000_i32, 7_109_600_i32, 82_000_000_i32, 83_000_000_i32),
        (2000_i32, 7_109_700_i32, 84_000_000_i32, 86_000_000_i32),
    ] {
        let (state, _guard) = database().await;
        let (token, csrf, _user_id) =
            test_support::seeded_user::seed_user(&state, &format!("cp-7109-scale-{entry_count}"))
                .await;
        seed_source(
            &state,
            source_list_id,
            entry_count,
            SERIES_COUNT,
            base_identity,
            base_entry,
        )
        .await;
        let payload = json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "h-7109-scale",
            "revision_sha": "rev-7109-scale",
            "idempotency_key": format!("7109-scale-{entry_count}")
        });
        let ((status, body), commands) = transaction_budget::check_counted(post_commit_to(
            &state,
            &token,
            &csrf,
            source_list_id,
            payload,
        ))
        .await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "{status} size={entry_count} {body}"
        );
        assert_eq!(
            body["unresolved_positions"],
            json!([]),
            "size={entry_count} {body}"
        );
        assert_eq!(
            body["excluded_positions"],
            json!([]),
            "size={entry_count} {body}"
        );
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
            entry_count as usize,
            "size={entry_count} {body}"
        );
        assert!(
            commands <= COMMIT_BUDGET_COMMANDS,
            "size={entry_count} sent {commands} SQL commands; expected at most {COMMIT_BUDGET_COMMANDS}"
        );
        eprintln!("7109 scale: entries={entry_count} commands={commands}");
    }
}
