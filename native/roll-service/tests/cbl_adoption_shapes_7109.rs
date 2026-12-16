#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Focused #7109 budget shapes: collection-volume exclusion and
//! same-name distinct volumes through the real adoption router. Sibling
//! of `cbl_adoption_7109_bounded.rs`, split to keep each file bounded.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const ENTRY_COUNT: i32 = 234;
const SERIES_COUNT: i32 = 17;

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
    // The excluded volume is the only thing this source targets, so the reader
    // must end with no thread at all. Count every thread rather than matching
    // a title prefix: a prefix that no longer matches would make the check
    // pass while threads were silently created.
    let threads: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM threads WHERE user_id = $1",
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
    // The adopted entries must land in exactly one thread, and it must not be
    // the 2007 volume. Assert membership rather than a title prefix: the
    // bounded-seating allocation (#7109/#7180) names a new thread from the
    // source series plus its volume year ("Nova (2013)") and only reads the
    // former `CBL:` title for compatibility, so a prefix filter would silently
    // stop proving anything if the naming rule changed again.
    let adopted_threads: Vec<(i32, String)> = conn
        .query(
            "SELECT DISTINCT t.id, t.title FROM custom_cbl_entries e \
             JOIN issues i ON i.id = e.issue_id JOIN threads t ON t.id = i.thread_id \
             WHERE e.list_id = $1 ORDER BY t.id",
            &[&list_id],
        )
        .await
        .expect("adopted volume threads")
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        adopted_threads.len(),
        1,
        "the 2013 adoption must land in exactly one thread: {adopted_threads:?}"
    );
    let (adopted_thread_id, adopted_title) = &adopted_threads[0];
    assert_ne!(
        *adopted_thread_id, 7199301,
        "2013 entries must not join the 2007 thread"
    );
    // `series_name` is "Nova" and the source volume year is 2013, so the
    // bounded-seating allocation names its new thread from those two facts.
    assert_eq!(adopted_title, "Nova (2013)", "{body}");
    // The disambiguation is driven by the confirmed series identity, so the
    // new thread carries the 2013 series mapping exactly like the owned one.
    let confirmed: Vec<String> = conn
        .query(
            "SELECT e.external_id FROM thread_external_series_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.thread_id = $1 AND m.status = 'confirmed' ORDER BY e.external_id",
            &[adopted_thread_id],
        )
        .await
        .expect("new thread series mapping")
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(confirmed, vec!["4050-7109013".to_string()]);
}
