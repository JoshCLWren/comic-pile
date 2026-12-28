#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #5886 DB-backed rehearsal for `U1797800098__drop_obsolete_sessions_storage`:
//! dropping the retired session tables/columns preserves durable history and
//! undo evidence, removes every session index/FK, and leaves the event-owner
//! trigger attributing and validating new rows from real owned references.

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

const DROP_SESSIONS: i32 = 1797800098;
static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("RUST_ROLL_TEST_DATABASE_URL"))
        .expect("MIGRATE_TEST_DATABASE_URL or RUST_ROLL_TEST_DATABASE_URL is required for migration runner tests");
    local_server::assert_local_server(&url);
    url
}

fn with_database(url: &str, database: &str) -> String {
    let (head, tail) = url.rsplit_once('/').expect("URL has a database path");
    format!(
        "{head}/{database}{}",
        tail.find('?').map_or("", |index| &tail[index..])
    )
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_drop_sessions_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        Scratch {
            url: with_database(&admin_url(), &name),
            name,
        }
    }

    async fn client(&self) -> Client {
        connect(&self.url).await.unwrap()
    }

    async fn drop_database(self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .await
            .unwrap();
    }
}

fn all_migrations() -> Vec<refinery::Migration> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut entries: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem.split_once("__").unwrap();
            let version: i32 = prefix.get(1..).unwrap().parse().unwrap();
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    entries.sort_by_key(|(version, _, _)| *version);
    entries
        .into_iter()
        .map(|(_, name, sql)| refinery::Migration::unapplied(&name, &sql).unwrap())
        .collect()
}

/// A populated pre-drop state: a legacy session row, a session-linked event
/// whose owner is inferred by the old trigger, and a live delta snapshot.
const SEED: &str = r#"
    INSERT INTO users (id, username) VALUES (9301, 'legacy-reader');
    INSERT INTO threads
        (id, user_id, title, status, issues_remaining, queue_position)
    VALUES (9302, 9301, 'Saga', 'active', 1, 1);
    INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
    VALUES (9303, 9302, '1', 'read', NOW(), 1);
    INSERT INTO sessions
        (id, user_id, started_at, start_die, pending_thread_id, pending_issue_id)
    VALUES (9304, 9301, NOW(), 6, 9302, 9303);
    INSERT INTO events
        (id, user_id, type, timestamp, session_id, thread_id, issue_id,
         issue_number, rating, die, die_after, context)
    VALUES (9305, NULL, 'rate', NOW(), 9304, 9302, 9303, '1', 4.5, 6, 8,
            '{"source":"legacy"}'::json);
    INSERT INTO snapshots
        (id, user_id, event_id, thread_states, session_state, created_at,
         expires_at, description, snapshot_kind, schema_version)
    VALUES (9306, 9301, 9305, '{"_version": 2}'::json, '{}'::json, NOW(),
            NOW() + interval '90 days', 'After rating', 'delta', 2);
"#;

#[tokio::test]
async fn drop_preserves_history_and_rebuilds_event_owner_trigger() {
    use refinery::Runner;

    let db = Scratch::create().await;
    let mut client = db.client().await;
    // This test owns the drop migration only; later migrations are unrelated
    // and must not change what it applies.
    let all: Vec<refinery::Migration> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() <= DROP_SESSIONS)
        .collect();
    let before: Vec<refinery::Migration> = all
        .iter()
        .filter(|migration| migration.version() < DROP_SESSIONS)
        .cloned()
        .collect();
    // Everything in the run set at or after the drop is pending; derive it
    // from that set instead of pinning a list that a later migration extends.
    let pending: Vec<i32> = all
        .iter()
        .map(refinery::Migration::version)
        .filter(|version| *version >= DROP_SESSIONS)
        .collect();
    let mut runner = Runner::new(&before);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();

    client.batch_execute(SEED).await.unwrap();
    let owner_before: Option<i32> = client
        .query_one("SELECT user_id FROM events WHERE id = 9305", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        owner_before,
        Some(9301),
        "the pre-drop trigger infers owner from the session"
    );

    let mut runner = Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let report = runner.run_async(&mut client).await.unwrap();
    let applied: Vec<i32> = report
        .applied_migrations()
        .iter()
        .map(|migration| migration.version())
        .collect();
    assert_eq!(
        applied, pending,
        "only migrations at or after the drop are pending"
    );

    // Every retired object is gone, including indexes that referenced the
    // dropped session columns.
    let sessions: bool = client
        .query_one("SELECT to_regclass('public.sessions') IS NOT NULL", &[])
        .await
        .unwrap()
        .get(0);
    assert!(!sessions, "sessions table must be dropped");
    let sequence: bool = client
        .query_one(
            "SELECT to_regclass('public.sessions_id_seq') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!sequence, "sessions sequence must be dropped");
    let event_session_column: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns
             WHERE table_schema = 'public' AND table_name = 'events'
               AND column_name = 'session_id')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!event_session_column, "events.session_id must be dropped");
    let session_indexes: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_class
             WHERE relname LIKE 'ix_session%' OR relname LIKE 'ix_event_session%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(session_indexes, 0, "no session index may remain");

    // Durable history and live undo evidence survive unchanged.
    let event = client
        .query_one(
            "SELECT user_id, type, thread_id, issue_id, issue_number, rating,
                    die, die_after, context->>'source'
             FROM events WHERE id = 9305",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(event.get::<_, Option<i32>>(0), Some(9301));
    assert_eq!(event.get::<_, String>(1), "rate");
    assert_eq!(event.get::<_, Option<i32>>(2), Some(9302));
    assert_eq!(event.get::<_, Option<i32>>(3), Some(9303));
    assert_eq!(event.get::<_, Option<String>>(4).as_deref(), Some("1"));
    assert_eq!(event.get::<_, Option<f64>>(5), Some(4.5));
    assert_eq!(event.get::<_, Option<i32>>(6), Some(6));
    assert_eq!(event.get::<_, Option<i32>>(7), Some(8));
    assert_eq!(event.get::<_, Option<String>>(8).as_deref(), Some("legacy"));

    let snapshot = client
        .query_one(
            "SELECT user_id, event_id, snapshot_kind, schema_version,
                    thread_states::jsonb = '{\"_version\": 2}'::jsonb,
                    expires_at > NOW()
             FROM snapshots WHERE id = 9306",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(snapshot.get::<_, Option<i32>>(0), Some(9301));
    assert_eq!(snapshot.get::<_, Option<i32>>(1), Some(9305));
    assert_eq!(
        snapshot.get::<_, Option<String>>(2).as_deref(),
        Some("delta")
    );
    assert_eq!(snapshot.get::<_, Option<i32>>(3), Some(2));
    assert!(snapshot.get::<_, bool>(4));
    assert!(snapshot.get::<_, bool>(5));

    // The rebuilt ownership trigger still attributes a missing owner from an
    // owned thread and rejects conflicting ownership with no session branches.
    let inferred: i32 = client
        .query_one(
            "INSERT INTO events (type, timestamp, thread_id, rating, die_after)
             VALUES ('rate', NOW(), 9302, 4.0, 6)
             RETURNING user_id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        inferred, 9301,
        "event owner is inferred from the owned thread"
    );
    assert!(
        client
            .execute(
                "INSERT INTO events (type, timestamp, user_id, thread_id)
                 VALUES ('rate', NOW(), 2, 9302)",
                &[],
            )
            .await
            .is_err(),
        "conflicting event owner must still fail"
    );

    db.drop_database().await;
}
