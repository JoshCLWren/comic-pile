//! Harness for the #7109 production-shape adoption regression. Kept beside
//! the fixture catalog so the test file itself stays focused on assertions.
//!
//! `use super::*` makes the test module's imports (axum, `db`, `test_support`,
//! `Value`, `Arc`, `Duration`, `StatusCode`, `ServiceExt`, ...) available here,
//! matching the other `tests/fixtures/cbl/*` modules.
use super::*;

pub(super) const SOURCE_LIST_ID: i32 = 710_905;
pub(super) const ENTRY_COUNT: usize = 234;
pub(super) const SERIES_COUNT: usize = 17;
pub(super) const OWNED_THREAD_ID: i32 = 7_199_401;
pub(super) const OWNED_SERIES_ID: &str = "18216";
pub(super) const SIBLING_SERIES_ID: &str = "42808";
pub(super) const CORPS_2006_SERIES_ID: &str = "18248";
pub(super) const CORPS_2011_SERIES_ID: &str = "42916";
/// The incident's ingress deadline: the commit must finish inside it.
pub(super) const COMMIT_BUDGET: Duration = Duration::from_secs(10);
pub(super) const COMMIT_MAX_STATEMENTS: usize =
    comicpile_roll_service::issue_identity::ADOPTION_COMMIT_MAX_STATEMENTS;

pub(super) fn fixture_entries() -> Vec<Value> {
    let entries: Vec<Value> = serde_json::from_str(include_str!("source_231.json"))
        .expect("saved public catalog fixture");
    assert_eq!(entries.len(), ENTRY_COUNT);
    entries
}

/// The fixture only stays meaningful while it keeps the production shape:
/// 17 distinct series sharing 15 names, i.e. exactly two same-name pairs.
pub(super) fn assert_fixture_shape(entries: &[Value]) {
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
pub(super) fn entries_of<'a>(entries: &'a [Value], series_id: &str) -> Vec<&'a Value> {
    entries
        .iter()
        .filter(|entry| entry["series_id"] == series_id)
        .collect()
}

pub(super) fn issue_numbers(entries: &[Value], series_id: &str) -> Vec<String> {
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
pub(super) fn expected_seating(numbers: &[String]) -> Vec<String> {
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

pub(super) async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

pub(super) async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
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

pub(super) async fn post_commit(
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
pub(super) async fn seed(state: &Arc<AppState>, entries: &[Value], user_id: i32) {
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
        &[&OWNED_THREAD_ID, &user_id, &(owned_numbers.len() as i32)],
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

/// The thread confirmed to `series_id`, its title, and its issues in seating
/// order.
pub(super) async fn thread_for_series(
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

/// Counts driver commands on this test's current-thread runtime from
/// `START TRANSACTION` through `COMMIT` (the same recorder shape the
/// membership suite uses, duplicated here because that fixture is private
/// to its own test binary). Bound parameter values are never formatted.
pub(super) mod transaction_budget {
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
