//! One migrated template database shared by the migrate tests, cloned per test.
//!
//! Replaying the whole migration chain takes most of a minute on its own, and
//! several replays at once on one Postgres took almost five minutes each
//! (#8419). The tests that only need the migrated schema clone it here;
//! `snapshot_created_at_dst` still replays the chain from an empty database.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use comicpile_migrate::{connect, run};
use tokio_postgres::Client;

/// Advisory-lock key (on the base database) serializing template use.
const TEMPLATE_LOCK: i64 = 4_535_000_004;
/// Not `_tpl_`: the roll-service test sweep drops its own superseded templates.
const MARKER: &str = "_migtpl_";

pub fn admin_url() -> String {
    std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("MIGRATE_DATABASE_URL"))
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("RUST_ROLL_TEST_DATABASE_URL, MIGRATE_DATABASE_URL, or DATABASE_URL is required")
}

pub fn with_db(url: &str, db: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    let prefix = base.rsplit_once('/').map(|(p, _)| p).expect("url path");
    match query {
        Some(query) => format!("{prefix}/{db}?{query}"),
        None => format!("{prefix}/{db}"),
    }
}

/// Create `database` as a copy of the fully migrated template.
pub async fn create_migrated_database(admin: &Client, admin_url: &str, database: &str) {
    admin
        .execute("SELECT pg_advisory_lock($1)", &[&TEMPLATE_LOCK])
        .await
        .expect("template lock");
    let template = ensure_template(admin, admin_url).await;
    execute(
        admin,
        format!("CREATE DATABASE \"{database}\" TEMPLATE \"{template}\""),
    )
    .await;
    admin
        .execute("SELECT pg_advisory_unlock($1)", &[&TEMPLATE_LOCK])
        .await
        .expect("template unlock");

    // A clone must leave the migration runner nothing to do.
    let mut client = connect(&with_db(admin_url, database))
        .await
        .expect("connect cloned db");
    let report = run(&mut client).await.expect("check cloned migrations");
    assert!(
        report.applied.is_empty() && report.adopted.is_empty(),
        "the cloned database is behind the migration chain: {report:?}"
    );
}

/// Name of the template for the current migrations and runner; built on first
/// use. Caller holds [`TEMPLATE_LOCK`].
async fn ensure_template(admin: &Client, admin_url: &str) -> String {
    let base: String = admin
        .query_one("SELECT current_database()::text", &[])
        .await
        .expect("base database name")
        .get(0);
    let template = format!("{base}{MARKER}{:016x}", fingerprint());
    let exists = admin
        .query_opt("SELECT 1 FROM pg_database WHERE datname = $1", &[&template])
        .await
        .expect("template probe")
        .is_some();
    if exists {
        return template;
    }

    drop_superseded(admin, &base).await;
    // Built under another name and renamed, so an existing template is complete.
    let building = format!("{template}_b");
    execute(admin, format!("DROP DATABASE IF EXISTS \"{building}\"")).await;
    execute(admin, format!("CREATE DATABASE \"{building}\"")).await;
    let mut client = connect(&with_db(admin_url, &building))
        .await
        .expect("connect template db");
    run(&mut client).await.expect("run migrations");
    drop(client);
    execute(
        admin,
        format!("ALTER DATABASE \"{building}\" RENAME TO \"{template}\""),
    )
    .await;
    template
}

async fn drop_superseded(admin: &Client, base: &str) {
    let rows = admin
        .query(
            "SELECT datname::text FROM pg_database WHERE starts_with(datname, $1)",
            &[&format!("{base}{MARKER}")],
        )
        .await
        .expect("list old templates");
    for row in rows {
        let name: String = row.get(0);
        execute(admin, format!("DROP DATABASE IF EXISTS \"{name}\"")).await;
    }
}

/// Changes whenever a migration file or the runner changes.
fn fingerprint() -> u64 {
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
    let mut paths: Vec<_> = std::fs::read_dir(directory)
        .expect("migrations directory")
        .map(|entry| entry.expect("migration entry").path())
        .collect();
    paths.sort();

    let mut hasher = DefaultHasher::new();
    include_str!("../../src/lib.rs").hash(&mut hasher);
    for path in paths {
        path.file_name().hash(&mut hasher);
        std::fs::read(&path)
            .expect("migration file")
            .hash(&mut hasher);
    }
    hasher.finish()
}

async fn execute(admin: &Client, sql: String) {
    admin
        .batch_execute(&sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error:?}"));
}
