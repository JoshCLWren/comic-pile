use super::*;

/// Public catalog fields only. Database identities are assigned locally.
#[tokio::test]
async fn green_lantern_source_adoption_preserves_issue_order() {
    check_source(234, false).await;
}

#[tokio::test]
async fn adoption_500() {
    check_source(500, false).await;
}

#[tokio::test]
async fn adoption_1000() {
    check_source(1000, false).await;
}

#[tokio::test]
async fn adoption_2000() {
    check_source(2000, false).await;
}

#[tokio::test]
async fn adoption_observes_concurrent_queue_insertion() {
    check_source(234, true).await;
}

async fn check_source(size: usize, concurrent: bool) {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-7109-order").await;
    let conn = db::checkout(&state).await.unwrap();
    let mut entries: Vec<Value> = serde_json::from_str(include_str!("source_231.json")).unwrap();
    assert_eq!(entries.len(), 234);
    for index in 234..size {
        let mut entry = entries[index % 234].clone();
        entry["position"] = json!(index + 1);
        entry["issue_number"] = json!((10000 + index).to_string());
        entry["issue_id"] = json!((90000000 + index).to_string());
        entries.push(entry);
    }
    let source = serde_json::to_string(&entries).unwrap();
    conn.batch_execute(&format!(
        "
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (7109, 'fixture', 'rev-7109', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (231, 7109, 'DC/GL.cbl', 'Green Lantern by Geoff Johns', {size},
                'h-7109', 'rev-7109', TRUE, NOW(), NOW());
    "
    ))
    .await
    .unwrap();
    conn.execute("
        INSERT INTO external_identities
            (provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT DISTINCT 'comicvine', kind, ext, '{}'::jsonb, NOW(), NOW()
        FROM jsonb_array_elements($1::text::jsonb) e
        CROSS JOIN LATERAL (VALUES ('series', e->>'series_id'), ('issue', e->>'issue_id')) ids(kind,ext)
        ON CONFLICT DO NOTHING", &[&source]).await.unwrap();
    let inserted = conn
        .execute(
            "
        INSERT INTO cbl_source_entries
            (list_id, position, series_name, issue_number, volume_year, publication_year,
             external_issue_identity_id, external_series_identity_id, created_at)
        SELECT 231, (e->>'position')::int, e->>'series_name', e->>'issue_number',
               (e->>'volume_year')::int, (e->>'publication_year')::int, i.id, s.id, NOW()
        FROM jsonb_array_elements($1::text::jsonb) e
        JOIN external_identities i ON i.provider='comicvine' AND i.entity_type='issue'
            AND i.external_id=e->>'issue_id'
        JOIN external_identities s ON s.provider='comicvine' AND s.entity_type='series'
            AND s.external_id=e->>'series_id'",
            &[&source],
        )
        .await
        .unwrap();
    assert_eq!(inserted, size as u64);
    if concurrent {
        let user = user_id_for(&state, "cp-7109-order").await;
        conn.execute(
            "WITH returning_thread AS (
                INSERT INTO threads(user_id,title,issues_remaining,queue_position,status,created_at)
                VALUES ($1,'Returning series',0,0,'active',NOW()) RETURNING id
             )
             INSERT INTO thread_external_series_mappings
                (thread_id,external_identity_id,status,evidence_source,created_at,updated_at)
             SELECT r.id,e.external_series_identity_id,'confirmed','cbl_adoption_commit',NOW(),NOW()
             FROM returning_thread r CROSS JOIN cbl_source_entries e
             WHERE e.list_id=231 AND e.position=1",
            &[&user],
        )
        .await
        .unwrap();
    }
    drop(conn);
    let request = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/231/adoption-commits",
        &token,
        &csrf,
        Some(
            json!({"entry_decisions": {}, "series_decisions": [], "series_overrides": [],
                    "content_hash": "h-7109", "revision_sha": "rev-7109"}),
        ),
    );
    let user = user_id_for(&state, "cp-7109-order").await;
    let (status, body) = if concurrent {
        let mut writer = db::checkout(&state).await.unwrap();
        let tx = writer.transaction().await.unwrap();
        tx.query_one("SELECT pg_advisory_xact_lock(699001,$1)", &[&user])
            .await
            .unwrap();
        let sibling = async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let blocked: bool = tx
                        .query_one(
                            "SELECT EXISTS(
                        SELECT 1 FROM pg_locks WHERE locktype='advisory'
                        AND pg_backend_pid() = ANY(pg_blocking_pids(pid)) AND NOT granted
                    )",
                            &[],
                        )
                        .await
                        .unwrap()
                        .get(0);
                    if blocked {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("adoption must wait for the reader queue writer");
            tx.execute("INSERT INTO threads(user_id,title,issues_remaining,queue_position,status,created_at)
                        VALUES ($1,'Concurrent series',1,1,'active',NOW())", &[&user]).await.unwrap();
            tx.commit().await.unwrap();
        };
        tokio::join!(request, sibling).0
    } else {
        transaction_budget::check(transaction_budget::FRESH_MAX_COMMANDS, request).await
    };
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = i32::try_from(body["custom_cbl_list_id"].as_i64().unwrap()).unwrap();
    if !concurrent {
        // A second reader exercises the already-persisted shared definition,
        // not the first reader's receipt replay.
        let (warm_token, warm_csrf) = register_and_login(&state, "cp-7109-warm").await;
        let warm_request = authed_json(
            &state,
            "POST",
            "/api/v2/reading-lists/231/adoption-commits",
            &warm_token,
            &warm_csrf,
            Some(
                json!({"entry_decisions": {}, "series_decisions": [], "series_overrides": [],
                        "content_hash": "h-7109", "revision_sha": "rev-7109"}),
            ),
        );
        let (warm_status, warm_body) =
            transaction_budget::check(transaction_budget::WARM_MAX_COMMANDS, warm_request).await;
        assert_eq!(warm_status, StatusCode::CREATED, "{warm_body}");
        let warm_id = i32::try_from(warm_body["custom_cbl_list_id"].as_i64().unwrap()).unwrap();
        assert_ne!(warm_id, list_id);
        let connection = db::checkout(&state).await.unwrap();
        let linked = connection
            .query_one(
                "SELECT count(*), count(DISTINCT definition_id)
                 FROM global_cbl_definition_adoptions
                 WHERE custom_cbl_list_id IN ($1, $2)",
                &[&list_id, &warm_id],
            )
            .await
            .unwrap();
        assert_eq!((linked.get::<_, i64>(0), linked.get::<_, i64>(1)), (2, 1));
    }
    let conn = db::checkout(&state).await.unwrap();
    let ranks: Vec<i32> = conn
        .query(
            "SELECT queue_position FROM threads WHERE user_id=$1 ORDER BY queue_position",
            &[&user],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(ranks, (1..=17 + i32::from(concurrent)).collect::<Vec<_>>());
    if concurrent {
        let returning_rank: i32 = conn
            .query_one(
                "SELECT queue_position FROM threads WHERE user_id=$1 AND title='Returning series'",
                &[&user],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(
            returning_rank, 2,
            "first admitted series must follow the concurrent writer"
        );
    }
    let actual: Vec<String> = conn
        .query(
            "
        SELECT i.external_id FROM custom_cbl_entries e
        JOIN issue_external_identity_mappings m ON m.issue_id=e.issue_id AND m.status='confirmed'
        JOIN external_identities i ON i.id=m.external_identity_id AND i.provider='comicvine'
        WHERE e.list_id=$1 ORDER BY e.position",
            &[&list_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();

    let expected: Vec<_> = entries
        .iter()
        .map(|e| e["issue_id"].as_str().unwrap())
        .collect();
    assert_eq!(actual, expected);
}

#[tokio::test]
async fn repeated_identity_adoption_does_not_create_an_empty_series() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-7109-repeat").await;
    let user = user_id_for(&state, "cp-7109-repeat").await;
    let conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(&format!(
        "
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (7109, 'fixture', 'rev-7109', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists (id, source_id, source_path, name, declared_issue_count, content_hash,
                                     revision_sha, active, created_at, updated_at)
        VALUES (231, 7109, 'repeat.cbl', 'Repeated identity fixture', 3, 'h-7109', 'rev-7109', TRUE, NOW(), NOW());
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (710901, 'comicvine', 'series', '710901', '{{}}', NOW(), NOW()),
               (710902, 'comicvine', 'series', '710902', '{{}}', NOW(), NOW()),
               (710903, 'comicvine', 'issue', '710903', '{{}}', NOW(), NOW());
        INSERT INTO cbl_source_entries (list_id, position, series_name, issue_number, volume_year,
                                        external_issue_identity_id, external_series_identity_id, created_at)
        VALUES (231, 1, 'Existing series', '1', 2020, 710903, 710901, NOW()),
               (231, 2, 'Existing series', '1', 2020, 710903, 710901, NOW()),
               (231, 3, 'Alternate series', '99', 2021, 710903, 710902, NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status,
                             total_issues, reading_progress, created_at)
        VALUES (710910, {user}, 'Existing series', 1, 1, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (710911, 710910, '1', 'unread', NOW(), 1);
        INSERT INTO thread_external_series_mappings
               (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (710910, 710901, 'confirmed', 'test', NOW(), NOW());
        "
    ))
    .await
    .unwrap();
    drop(conn);
    let (status, body) = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/231/adoption-commits",
        &token,
        &csrf,
        Some(
            json!({"entry_decisions": {}, "series_decisions": [], "series_overrides": [],
                    "content_hash": "h-7109", "revision_sha": "rev-7109"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["reused_positions"], json!([1, 2, 3]), "{body}");
    let conn = db::checkout(&state).await.unwrap();
    let threads = conn
        .query(
            "SELECT id FROM threads WHERE user_id=$1 ORDER BY id",
            &[&user],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, i32>(0))
        .collect::<Vec<_>>();
    assert_eq!(
        threads,
        vec![710910],
        "reusing an issue must not materialize another series"
    );
}

/// Counts database commands sent by the real handler on this test's
/// current-thread Tokio runtime, not Parse/Bind messages or provider work.
pub(super) mod transaction_budget {
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        future::Future,
        sync::Once,
    };

    #[derive(Clone, Copy, Debug)]
    enum Phase {
        AwaitingStart,
        Counting(usize),
        Committed(usize),
    }

    // Per-scenario measured ceilings, kept separate from the 49-command
    // product budget used by the populated-library suites. This fixture's
    // recorder logged 36 commands on the source-231 empty-library shape
    // (#7121); the scoped fallback load (#7109 remainder) issues one extra
    // statement because source entries carry confirmed series identities,
    // and logged 37 on that same shape. The #7648 receipt dual-write adds
    // three set-based statements to the same commit transaction, after the
    // pre-existing receipt upsert: one DELETE clearing both child tables,
    // INSERT positions, INSERT overlap decisions. The #7650 source-link
    // mirror adds one more: its typed children are cleared inside the
    // source-link upsert, then every table is refilled by one statement.
    // None is eliminable waste: each typed parent is upserted per (reader,
    // source list), so stale children must be deleted before the replace,
    // and each insert is one statement regardless of entry count. The #7813
    // fix adds one more: a new order can block or free comics, so the commit
    // stores the reader's blocked flags with one set-based UPDATE. The
    // recorded value is therefore 42, and a 43-command regression in either
    // the fresh or the warm commit must fail here.
    pub(super) const FRESH_MAX_COMMANDS: usize = 42;
    pub(super) const WARM_MAX_COMMANDS: usize = 42;

    thread_local! { static PHASE: Cell<Option<Phase>> = const { Cell::new(None) }; }
    thread_local! {
        static PREPARED: RefCell<HashMap<String, String>> = RefCell::default();
        static LAST: RefCell<Option<String>> = const { RefCell::new(None) };
    }
    struct Recorder;

    pub(crate) fn install() {
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            log::set_logger(&Recorder).expect("install test command recorder");
            log::set_max_level(log::LevelFilter::Debug);
        });
    }

    /// Forget the attempt that hit the deadline, and name the statement it was
    /// running.
    pub(crate) fn restart() -> String {
        if PHASE.get().is_some() {
            PHASE.set(Some(Phase::AwaitingStart));
        }
        LAST.take().unwrap_or_else(|| "none".to_string())
    }

    /// Remember statement text from prepare events and which one ran last.
    /// Bound values follow " with parameters" and are never kept.
    fn remember(record: &log::Record<'_>) {
        let message = record.args().to_string();
        if record.target() == "tokio_postgres::prepare" {
            if let Some((name, sql)) = message
                .strip_prefix("preparing query ")
                .and_then(|rest| rest.split_once(' '))
            {
                let sql = sql.split_once(": ").map_or(sql, |(_, sql)| sql);
                let sql = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                PREPARED.with_borrow_mut(|known| {
                    known.insert(name.trim_end_matches(':').to_string(), sql)
                });
            }
            return;
        }
        if let Some(rest) = message.strip_prefix("executing statement ") {
            let name = rest.split(' ').next().unwrap_or_default();
            let sql = PREPARED.with_borrow(|known| known.get(name).cloned());
            LAST.set(Some(sql.unwrap_or_else(|| name.to_string())));
        }
    }

    impl log::Log for Recorder {
        fn enabled(&self, meta: &log::Metadata<'_>) -> bool {
            meta.level() == log::Level::Debug
                && matches!(
                    meta.target(),
                    "tokio_postgres::query"
                        | "tokio_postgres::simple_query"
                        | "tokio_postgres::prepare"
                )
        }

        fn log(&self, record: &log::Record<'_>) {
            if !self.enabled(record.metadata()) {
                return;
            }
            if record.target() != "tokio_postgres::simple_query" {
                remember(record);
            }
            let Some(phase) = PHASE.get() else { return };
            if record.target() == "tokio_postgres::prepare" {
                return;
            }
            if record.target() == "tokio_postgres::query" {
                if let Phase::Counting(n) = phase {
                    PHASE.set(Some(Phase::Counting(n + 1)));
                }
                return;
            }
            let message = record.args().to_string();
            match (phase, message.as_str()) {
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

    pub async fn check<F: Future>(max_commands: usize, request: F) -> F::Output {
        install();
        assert!(PHASE.replace(Some(Phase::AwaitingStart)).is_none());
        let response = request.await;
        let phase = PHASE.replace(None);
        let Some(Phase::Committed(commands)) = phase else {
            panic!("adoption did not commit a recorded transaction: {phase:?}");
        };
        // The established materialization phase uses nine commands. A low
        // count indicates driver instrumentation stopped observing queries.
        assert!(
            commands >= 10,
            "driver recorder observed only {commands} commands"
        );
        assert!(
            commands <= max_commands,
            "adoption sent {commands} SQL commands; expected at most {max_commands}"
        );
        response
    }
}
