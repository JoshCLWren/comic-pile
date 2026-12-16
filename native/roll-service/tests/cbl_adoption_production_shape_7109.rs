#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7109 production-shape regression: the reported Green Lantern source, its
//! real 234 ordered entries across 17 confirmed ComicVine series, and two
//! same-name volume pairs ("Green Lantern" 2005/2011, "Green Lantern Corps"
//! 2006/2011).
//!
//! Sibling of `cbl_adoption_7109_bounded.rs`, which drives a synthetic
//! 234-entry/17-series grid. That grid has no series identities and no shared
//! series names, so it cannot show whether a large adoption reuses the right
//! volume when the reader already owns the *other* volume of the same name.
//! This test seeds the saved public catalog facts for source 231
//! (`tests/fixtures/cbl/source_231.json`, no reader data) and owns the 2005
//! Green Lantern volume before the commit:
//!
//! - every 2005 entry resolves onto the owned issues (confirmed-series
//!   title/number fallback), so the adoption reuses them instead of
//!   duplicating 66 comics;
//! - every 2011 entry must be created in its own thread even though the
//!   (series name, issue number) keys overlap, because the owned thread is
//!   confirmed to a different ComicVine series;
//! - both unowned "Green Lantern Corps" volumes stay separate threads;
//! - canonical membership keeps the exact source order and no issue appears
//!   in two volumes.
//!
//! The whole commit stays inside the ingress deadline and the measured
//! whole-transaction statement budget, so the incident's shape cannot
//! reintroduce per-entry round trips unnoticed.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::Duration,
};
use tower::ServiceExt;

const SOURCE_LIST_ID: i32 = 710_905;
const ENTRY_COUNT: usize = 234;
const SERIES_COUNT: usize = 17;
const OWNED_THREAD_ID: i32 = 7_199_401;
const OWNED_SERIES_ID: &str = "18216";
const SIBLING_SERIES_ID: &str = "42808";
const CORPS_2006_SERIES_ID: &str = "18248";
const CORPS_2011_SERIES_ID: &str = "42916";
/// The incident's ingress deadline: the commit must finish inside it.
const COMMIT_BUDGET: Duration = Duration::from_secs(10);
const COMMIT_MAX_STATEMENTS: usize =
    comicpile_roll_service::issue_identity::ADOPTION_COMMIT_MAX_STATEMENTS;

fn fixture_entries() -> Vec<Value> {
    let entries: Vec<Value> = serde_json::from_str(include_str!("fixtures/cbl/source_231.json"))
        .expect("saved public catalog fixture");
    assert_eq!(entries.len(), ENTRY_COUNT);
    entries
}

/// The fixture only stays meaningful while it keeps the production shape:
/// 17 distinct series sharing 15 names, i.e. exactly two same-name pairs.
fn assert_fixture_shape(entries: &[Value]) {
    let series: BTreeSet<&str> = entries
        .iter()
        .filter_map(|entry| entry["series_id"].as_str())
        .collect();
    assert_eq!(series.len(), SERIES_COUNT, "distinct source series");
    let mut series_per_name: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for entry in entries {
        let (Some(name), Some(series_id)) =
            (entry["series_name"].as_str(), entry["series_id"].as_str())
        else {
            panic!("entry without series name or id: {entry}");
        };
        series_per_name.entry(name).or_default().insert(series_id);
    }
    assert_eq!(series_per_name.len(), 15, "distinct source series names");
    let mut shared: Vec<(&str, Vec<&str>)> = series_per_name
        .into_iter()
        .filter(|(_, ids)| ids.len() > 1)
        .map(|(name, ids)| (name, ids.into_iter().collect()))
        .collect();
    shared.sort_unstable();
    assert_eq!(
        shared,
        vec![
            ("Green Lantern", vec!["18216", "42808"]),
            ("Green Lantern Corps", vec!["18248", "42916"]),
        ],
        "the two same-name volume pairs are the test's whole point"
    );
}

/// Source entries of one series, in catalog order.
fn entries_of<'a>(entries: &'a [Value], series_id: &str) -> Vec<&'a Value> {
    entries
        .iter()
        .filter(|entry| entry["series_id"] == series_id)
        .collect()
}

fn issue_numbers(entries: &[Value], series_id: &str) -> Vec<String> {
    entries_of(entries, series_id)
        .into_iter()
        .map(|entry| entry["issue_number"].as_str().unwrap().to_string())
        .collect()
}

/// Seating a series that owns no existing issues mirrors
/// `insert_number_in_natural_order`: ordinary numbers (`^[1-9][0-9]*$`) land
/// in ascending numeric order, while irregular labels such as `0` are appended
/// where they were first added. Both volume pairs put `0` after ordinary
/// numbers, so the expected order is ascending ordinary numbers then `0`.
fn expected_seating(numbers: &[String]) -> Vec<String> {
    fn ordinary(number: &str) -> bool {
        let mut bytes = number.bytes();
        matches!(bytes.next(), Some(first) if (b'1'..=b'9').contains(&first))
            && bytes.all(|byte| byte.is_ascii_digit())
    }
    let mut ordinary_numbers: Vec<&String> = numbers.iter().filter(|n| ordinary(n)).collect();
    ordinary_numbers.sort_by_key(|number| (number.len(), number.as_str()));
    let mut seated: Vec<String> = ordinary_numbers.into_iter().cloned().collect();
    seated.extend(numbers.iter().filter(|n| !ordinary(n)).cloned());
    seated
}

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

async fn post_commit(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    payload: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(format!(
            "/api/v2/reading-lists/{SOURCE_LIST_ID}/adoption-commits"
        ))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload.to_string()))
        .unwrap();
    send(state, request).await
}

/// Seed the real source catalog and the reader's owned 2005 volume.
async fn seed(state: &Arc<AppState>, entries: &[Value], user_id: i32) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.execute(
        "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
         VALUES ($1, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109p', NOW(), NOW(), NOW())",
        &[&SOURCE_LIST_ID],
    )
    .await
    .expect("seed source");
    conn.execute(
        "INSERT INTO cbl_source_lists
           (id, source_id, source_path, name, declared_issue_count, content_hash,
            revision_sha, active, created_at, updated_at)
         VALUES ($1, $1, 'DC/Green Lantern/Green Lantern.cbl',
            'Green Lantern by Geoff Johns', $2, 'h-7109p', 'rev-7109p', TRUE, NOW(), NOW())",
        &[&SOURCE_LIST_ID, &(ENTRY_COUNT as i32)],
    )
    .await
    .expect("seed list");
    let catalog = serde_json::to_string(entries).expect("serialize catalog");
    conn.execute(
        "INSERT INTO external_identities
             (provider, entity_type, external_id, metadata_json, created_at, updated_at)
         SELECT DISTINCT 'comicvine', kind, ext, '{}'::jsonb, NOW(), NOW()
         FROM jsonb_array_elements($1::text::jsonb) e
         CROSS JOIN LATERAL (VALUES ('series', e->>'series_id'), ('issue', e->>'issue_id')) ids(kind,ext)
         ON CONFLICT DO NOTHING",
        &[&catalog],
    )
    .await
    .expect("seed catalog identities");
    let inserted = conn
        .execute(
            "INSERT INTO cbl_source_entries
               (list_id, position, series_name, issue_number, volume_year,
                publication_year, external_issue_identity_id, external_series_identity_id, created_at)
             SELECT $1, (e->>'position')::int, e->>'series_name', e->>'issue_number',
                    (e->>'volume_year')::int, (e->>'publication_year')::int, i.id, s.id, NOW()
             FROM jsonb_array_elements($2::text::jsonb) e
             JOIN external_identities i ON i.provider='comicvine' AND i.entity_type='issue'
                 AND i.external_id=e->>'issue_id'
             JOIN external_identities s ON s.provider='comicvine' AND s.entity_type='series'
                 AND s.external_id=e->>'series_id'",
            &[&SOURCE_LIST_ID, &catalog],
        )
        .await
        .expect("seed entries");
    assert_eq!(inserted, ENTRY_COUNT as u64);
    // The reader owns the 2005 Green Lantern volume only, confirmed to its
    // ComicVine series but with no per-issue ComicVine mapping: resolution
    // has to reconcile it through the confirmed-series title/number fallback.
    let owned_numbers = issue_numbers(entries, OWNED_SERIES_ID);
    conn.execute(
        "INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status, total_issues,
            reading_progress, created_at)
         VALUES ($1, $2, 'Green Lantern (2005)', $3, 1, 'active', $3, 'not_started', NOW())",
        &[
            &OWNED_THREAD_ID,
            &user_id,
            &(owned_numbers.len() as i32),
        ],
    )
    .await
    .expect("seed owned volume");
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         SELECT ($1 + n::int), $2, number, 'unread', NOW(), n::int
         FROM unnest($3::text[]) WITH ORDINALITY AS owned(number, n)",
        &[&(OWNED_THREAD_ID + 100), &OWNED_THREAD_ID, &owned_numbers],
    )
    .await
    .expect("seed owned issues");
    conn.execute(
        "INSERT INTO thread_external_series_mappings
           (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
         SELECT $1, id, 'confirmed', 'test', NOW(), NOW()
         FROM external_identities
         WHERE provider='comicvine' AND entity_type='series' AND external_id=$2",
        &[&OWNED_THREAD_ID, &OWNED_SERIES_ID],
    )
    .await
    .expect("confirm owned series");
}

/// All issues of the thread confirmed to `series_id`, in seating order.
async fn thread_for_series(
    conn: &tokio_postgres::Client,
    user_id: i32,
    series_id: &str,
) -> (i32, String, Vec<String>) {
    let row = conn
        .query_one(
            "SELECT t.id, t.title FROM threads t
             JOIN thread_external_series_mappings m ON m.thread_id = t.id AND m.status = 'confirmed'
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE t.user_id = $1 AND e.provider = 'comicvine'
               AND e.entity_type = 'series' AND e.external_id = $2",
            &[&user_id, &series_id],
        )
        .await
        .unwrap_or_else(|_| panic!("thread confirmed to series {series_id}"));
    let thread_id: i32 = row.get(0);
    let title: String = row.get(1);
    let numbers: Vec<String> = conn
        .query(
            "SELECT issue_number FROM issues WHERE thread_id = $1 ORDER BY position, id",
            &[&thread_id],
        )
        .await
        .expect("thread issues")
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    (thread_id, title, numbers)
}

/// #7109: the real 234-entry/17-series source adopts in source order without
/// merging a same-name sibling volume into the reader's owned volume.
#[tokio::test]
async fn green_lantern_production_shape_adopts_without_merging_same_name_volumes_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-production").await;
    let entries = fixture_entries();
    assert_fixture_shape(&entries);
    seed(&state, &entries, user_id).await;

    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109p",
        "revision_sha": "rev-7109p",
        "idempotency_key": "7109-production-shape"
    });
    let (status, body) = tokio::time::timeout(
        COMMIT_BUDGET,
        transaction_budget::check_counted(post_commit(&state, &token, &csrf, payload)),
    )
    .await
    .expect("234-entry production-shape adoption exceeded its completion budget");
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");

    // Every 2005 entry reuses an owned issue; the 2011 sibling and the other
    // series are created. Nothing is unresolved or excluded.
    let owned_positions: Vec<i64> = entries_of(&entries, OWNED_SERIES_ID)
        .into_iter()
        .map(|entry| entry["position"].as_i64().unwrap())
        .collect();
    let mut reused: Vec<i64> = body["reused_positions"]
        .as_array()
        .expect("reused positions")
        .iter()
        .map(|value| value.as_i64().unwrap())
        .collect();
    reused.sort_unstable();
    let mut expected_reused = owned_positions.clone();
    expected_reused.sort_unstable();
    assert_eq!(
        reused, expected_reused,
        "every owned 2005 entry must reuse its issue: {body}"
    );
    assert_eq!(
        body["created_positions"].as_array().map(Vec::len),
        Some(ENTRY_COUNT - owned_positions.len()),
        "only the unowned volumes are created: {body}"
    );
    assert_eq!(body["unresolved_positions"], json!([]), "{body}");
    assert_eq!(body["excluded_positions"], json!([]), "{body}");

    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");

    // Canonical membership matches the source's exact ordered external ids.
    let actual: Vec<String> = conn
        .query(
            "SELECT i.external_id FROM custom_cbl_entries e
             JOIN issue_external_identity_mappings m ON m.issue_id=e.issue_id AND m.status='confirmed'
             JOIN external_identities i ON i.id=m.external_identity_id AND i.provider='comicvine'
             WHERE e.list_id=$1 ORDER BY e.position",
            &[&list_id],
        )
        .await
        .expect("ordered membership")
        .iter()
        .map(|row| row.get(0))
        .collect();
    let expected: Vec<String> = entries
        .iter()
        .map(|entry| entry["issue_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(actual, expected, "membership must keep exact source order");
    let distinct: i64 = conn
        .query_one(
            "SELECT count(DISTINCT issue_id)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("distinct members")
        .get(0);
    assert_eq!(distinct, ENTRY_COUNT as i64, "one membership per entry");

    // The reader's 2005 volume keeps exactly its own issues; the 2011 sibling
    // becomes its own thread with its own numbers, even though both volumes
    // share the name "Green Lantern" and overlapping issue numbers.
    let (owned_id, owned_title, owned_numbers_after) =
        thread_for_series(&conn, user_id, OWNED_SERIES_ID).await;
    assert_eq!(owned_id, OWNED_THREAD_ID, "2005 volume must not be replaced");
    assert_eq!(owned_title, "Green Lantern (2005)");
    let fixture_owned_numbers = issue_numbers(&entries, OWNED_SERIES_ID);
    assert_eq!(
        owned_numbers_after, fixture_owned_numbers,
        "owned 2005 volume keeps its 66 issues and gains none"
    );
    let (sibling_id, sibling_title, sibling_numbers_after) =
        thread_for_series(&conn, user_id, SIBLING_SERIES_ID).await;
    assert_ne!(
        sibling_id, OWNED_THREAD_ID,
        "2011 entries must not join the 2005 thread"
    );
    assert_eq!(sibling_title, "Green Lantern (2011)", "{body}");
    let expected_sibling: Vec<String> =
        (0..=20).map(|number| number.to_string()).collect();
    assert_eq!(
        sibling_numbers_after, expected_sibling,
        "the 2011 volume naturally seats numbers 0..20 in its own thread"
    );

    // Both memberships are disjoint and each 2005/2011 membership points at
    // its own volume, never across.
    let owned_members: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries e
             JOIN issues i ON i.id = e.issue_id
             WHERE e.list_id = $1 AND i.thread_id = $2",
            &[&list_id, &OWNED_THREAD_ID],
        )
        .await
        .expect("owned membership")
        .get(0);
    assert_eq!(owned_members, fixture_owned_numbers.len() as i64);
    let sibling_members: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries e
             JOIN issues i ON i.id = e.issue_id
             WHERE e.list_id = $1 AND i.thread_id = $2",
            &[&list_id, &sibling_id],
        )
        .await
        .expect("sibling membership")
        .get(0);
    assert_eq!(sibling_members, expected_sibling.len() as i64);

    // The second same-name pair is unowned: both volumes must still get
    // separate threads sized from their own source series.
    let (corps_2006_id, corps_2006_title, corps_2006_numbers) =
        thread_for_series(&conn, user_id, CORPS_2006_SERIES_ID).await;
    let (corps_2011_id, corps_2011_title, corps_2011_numbers) =
        thread_for_series(&conn, user_id, CORPS_2011_SERIES_ID).await;
    assert_ne!(corps_2006_id, corps_2011_id);
    assert_eq!(corps_2006_title, "Green Lantern Corps (2006)");
    assert_eq!(corps_2011_title, "Green Lantern Corps (2011)");
    let corps_2006_expected: Vec<String> = (1..=63).map(|number| number.to_string()).collect();
    assert_eq!(
        corps_2006_numbers, corps_2006_expected,
        "the 2006 Corps volume seats its own 63 issues"
    );
    assert_eq!(
        corps_2011_numbers.len(),
        entries_of(&entries, CORPS_2011_SERIES_ID).len()
    );
    let corps_2011_expected: Vec<String> = {
        let mut numbers = issue_numbers(&entries, CORPS_2011_SERIES_ID);
        numbers.sort_by_key(|number| number.parse::<i32>().unwrap_or(i32::MAX));
        numbers
    };
    assert_eq!(
        corps_2011_numbers, corps_2011_expected,
        "natural seating covers the 2011 Corps numbers including #0"
    );

    // Queue projection: the one owned volume plus the 16 created series fill
    // queue slots 1..=17 with one slot each, all active.
    let mut ranks: Vec<(i32, String)> = conn
        .query(
            "SELECT queue_position, status::text FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .expect("queue projection")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    ranks.sort_unstable();
    let positions: Vec<i32> = ranks.iter().map(|(position, _)| *position).collect();
    assert_eq!(
        positions,
        (1..=SERIES_COUNT as i32).collect::<Vec<_>>(),
        "adopted series occupy consecutive Queue slots"
    );
    assert!(
        ranks.iter().all(|(_, status)| status == "active"),
        "adopted threads are active: {ranks:?}"
    );

    // The durable receipt and shared-definition link are what a lost response
    // replays; their absence was the reported symptom.
    let receipt: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM cbl_adoption_receipts WHERE cbl_source_list_id = $1",
            &[&SOURCE_LIST_ID],
        )
        .await
        .expect("receipt count")
        .get(0);
    assert_eq!(receipt, 1, "adoption stores its receipt in the commit tx");
    let shared_link: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1",
            &[&list_id],
        )
        .await
        .expect("shared definition link count")
        .get(0);
    assert_eq!(shared_link, 1, "shared-definition integration must finish");
}

/// Counts driver commands on this test's current-thread runtime from
/// `START TRANSACTION` through `COMMIT` (the same recorder shape the
/// membership suite uses, duplicated here because that fixture is private
/// to its own test binary). Bound parameter values are never formatted.
mod transaction_budget {
    use std::{cell::Cell, future::Future, sync::Once};

    use super::COMMIT_MAX_STATEMENTS;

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

    pub async fn check_counted<F: Future>(request: F) -> F::Output {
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
        assert!(
            commands <= COMMIT_MAX_STATEMENTS,
            "adoption sent {commands} SQL commands; the bounded commit allows \
             at most {COMMIT_MAX_STATEMENTS}"
        );
        response
    }
}
