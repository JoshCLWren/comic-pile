#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the #7588 snapshot purge migration
//! (`U1797795459__purge_expired_snapshots`): every expired row and every
//! retired `session_start`/`legacy_full` row is deleted, live `delta` evidence
//! survives, and a re-run is a no-op because refinery records the version.
//!
//! Each test creates and drops its own scratch database on the local
//! disposable server named by `MIGRATE_TEST_DATABASE_URL`.

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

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
            "migrate_test_purge_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        let url = with_database(&admin_url(), &name);
        Scratch { name, url }
    }

    async fn client(&self) -> Client {
        connect(&self.url).await.unwrap()
    }

    async fn drop_database(&self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {}", self.name))
            .await
            .unwrap();
    }
}

/// The repository's real migrations, sorted the way the runner applies them,
/// as `(version, filename stem, SQL)`.
fn real_migrations() -> Vec<(i32, String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut migrations: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("read migrations directory {}: {error}", dir.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem
                .split_once("__")
                .unwrap_or_else(|| panic!("invalid migration filename: {}", path.display()));
            let version: i32 = prefix
                .get(1..)
                .unwrap_or_else(|| panic!("invalid migration prefix: {}", path.display()))
                .parse()
                .unwrap_or_else(|_| panic!("invalid migration version: {}", path.display()));
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    migrations.sort_by_key(|(version, _, _)| *version);
    migrations
}

#[tokio::test]
async fn purge_keeps_only_unexpired_delta_evidence() {
    use refinery::{Migration, Runner};

    let migrations = real_migrations();
    let purge_version = migrations
        .iter()
        .find(|(_, name, _)| name.ends_with("__purge_expired_snapshots"))
        .map(|(version, _, _)| *version)
        .expect("the #7588 purge migration exists");
    let constraint_version = migrations
        .iter()
        .find(|(_, name, _)| name.ends_with("__snapshots_snapshot_kind_notnull"))
        .map(|(version, _, _)| *version)
        .expect("the #7914 owner and kind migration exists");
    let prior: Vec<Migration> = migrations
        .iter()
        .filter(|(version, _, _)| *version != purge_version && *version != constraint_version)
        .map(|(_, name, sql)| Migration::unapplied(name, sql).unwrap())
        .collect();
    let all: Vec<Migration> = migrations
        .iter()
        .map(|(_, name, sql)| Migration::unapplied(name, sql).unwrap())
        .collect();

    let db = Scratch::create().await;
    let mut client = db.client().await;
    let mut runner = Runner::new(&prior);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();

    // Every kind, expired and unexpired. session_start/legacy_full are purged
    // by kind even when their expiry is still in the future.
    client
        .batch_execute(
            "INSERT INTO public.users (id, username) VALUES (758800, 'purge-owner');
             INSERT INTO public.snapshots
                 (id, user_id, created_at, expires_at, snapshot_kind, schema_version)
             VALUES
                 (758801, 758800, NOW() - interval '100 days', NOW() - interval '1 day', 'session_start', 1),
                 (758802, 758800, NOW(), NOW() + interval '90 days', 'session_start', 1),
                 (758803, 758800, NOW() - interval '100 days', NOW() - interval '1 day', 'legacy_full', 1),
                 (758804, 758800, NOW(), NOW() + interval '90 days', 'legacy_full', 1),
                 (758805, 758800, NOW() - interval '100 days', NOW() - interval '1 day', 'delta', 2),
                 (758806, 758800, NOW(), NOW() + interval '90 days', 'delta', 2);",
        )
        .await
        .unwrap();

    let mut runner = Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let report = runner.run_async(&mut client).await.unwrap();
    assert_eq!(
        report
            .applied_migrations()
            .iter()
            .map(|migration| migration.version())
            .collect::<Vec<_>>(),
        vec![purge_version, constraint_version],
        "purge precedes the new owner and kind constraints"
    );

    let rows = client
        .query(
            "SELECT id, snapshot_kind FROM public.snapshots ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    let remaining: Vec<(i32, String)> = rows.iter().map(|row| (row.get(0), row.get(1))).collect();
    assert_eq!(
        remaining,
        vec![(758806, "delta".to_string())],
        "only unexpired delta evidence remains (counts by kind: delta 1)"
    );

    // Re-run safety: refinery already recorded the version, so nothing is
    // applied and the surviving row set is unchanged.
    let mut runner = Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let replay = runner.run_async(&mut client).await.unwrap();
    assert!(
        replay.applied_migrations().is_empty(),
        "a re-run is a no-op"
    );
    let count: i64 = client
        .query_one("SELECT count(*) FROM public.snapshots", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);

    drop(client);
    db.drop_database().await;
}
