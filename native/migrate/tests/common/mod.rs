//! One migrated template database shared by the migrate tests, cloned per test.
//!
//! Replaying the whole migration chain takes most of a minute on its own, and
//! several replays at once on one Postgres took almost five minutes each
//! (#8419). The tests that only need the migrated schema clone the fully
//! migrated template here; `snapshot_created_at_dst` clones the template that
//! stops immediately before its conversion migration and applies the remaining
//! migrations per test.
//!
//! The data-only catalog seed migration is not executed into the templates:
//! its reference rows are never read by these tests and loading them dominates
//! the replay cost. The seed's history row is instead recorded from the
//! embedded migration's own name and checksum, so the chain still reads as
//! complete and refinery verifies that recorded checksum on every later run —
//! a changed seed file fails loudly instead of diverging silently.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use comicpile_migrate::{connect, run};
use refinery::Target;
use tokio_postgres::Client;

/// Advisory-lock key (on the base database) serializing template use.
const TEMPLATE_LOCK: i64 = 4_535_000_004;
/// Not `_tpl_`: the roll-service test sweep drops its own superseded templates.
const MARKER: &str = "_migtpl_";
/// Template role holding the schema immediately before one migration. A second
/// marker keeps the two roles' templates from dropping each other; it is also
/// not `_tpl_`, so the roll-service sweep leaves it alone.
const BEFORE_MARKER: &str = "_migpre_";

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
    let template = ensure_template(admin, admin_url, None).await;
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

/// Create `database` as a copy of the template holding the schema immediately
/// before `version`: every migration below `version` is recorded as applied
/// and the migration at `version` onward is still pending for the caller.
pub async fn create_database_before_migration(
    admin: &Client,
    admin_url: &str,
    database: &str,
    version: i32,
) {
    admin
        .execute("SELECT pg_advisory_lock($1)", &[&TEMPLATE_LOCK])
        .await
        .expect("template lock");
    let template = ensure_template(admin, admin_url, Some(version)).await;
    execute(
        admin,
        format!("CREATE DATABASE \"{database}\" TEMPLATE \"{template}\""),
    )
    .await;
    admin
        .execute("SELECT pg_advisory_unlock($1)", &[&TEMPLATE_LOCK])
        .await
        .expect("template unlock");
}

/// Name of the template for the current migrations, runner and role; built on
/// first use.
async fn ensure_template(
    admin: &Client,
    admin_url: &str,
    before: Option<i32>,
) -> String {
    let base: String = admin
        .query_one("SELECT current_database()::text", &[])
        .await
        .expect("base database name")
        .get(0);
    let (marker, fingerprint) = match before {
        None => (MARKER, fingerprint(None)),
        Some(version) => (BEFORE_MARKER, fingerprint(Some(version))),
    };
    let template = format!("{base}{marker}{fingerprint:016x}");
    let exists = admin
        .query_opt("SELECT 1 FROM pg_database WHERE datname = $1", &[&template])
        .await
        .expect("template probe")
        .is_some();
    if exists {
        return template;
    }

    drop_superseded(admin, &base, marker).await;
    // Built under another name and renamed, so an existing template is complete.
    let building = format!("{template}_b");
    execute(admin, format!("DROP DATABASE IF EXISTS \"{building}\"")).await;
    execute(admin, format!("CREATE DATABASE \"{building}\"")).await;
    let mut client = connect(&with_db(admin_url, &building))
        .await
        .expect("connect template db");
    apply_chain_without_seed(&mut client, before).await;
    drop(client);
    execute(
        admin,
        format!("ALTER DATABASE \"{building}\" RENAME TO \"{template}\""),
    )
    .await;
    template
}

async fn drop_superseded(admin: &Client, base: &str, marker: &str) {
    let rows = admin
        .query(
            "SELECT datname::text FROM pg_database WHERE starts_with(datname, $1)",
            &[&format!("{base}{marker}")],
        )
        .await
        .expect("list old templates");
    for row in rows {
        let name: String = row.get(0);
        execute(admin, format!("DROP DATABASE IF EXISTS \"{name}\"")).await;
    }
}

/// Apply the committed chain without executing the data-only seed migration.
///
/// Every migration below the first seed runs, then each seed migration's
/// history row is recorded from its embedded name and checksum, then the rest
/// of the chain (up to `before`, or the head) runs. The seed tables stay empty:
/// no migrate test reads the reference catalog rows, and the roll-service test
/// template already excludes the same `__seed_` migration on the same
/// convention.
async fn apply_chain_without_seed(client: &mut Client, before: Option<i32>) {
    let runner = comicpile_migrate::runner();
    let seeds: Vec<(i32, String, String)> = runner
        .get_migrations()
        .iter()
        .filter(|migration| migration.name().starts_with("seed"))
        .map(|migration| {
            (
                migration.version(),
                migration.name().to_string(),
                migration.checksum().to_string(),
            )
        })
        .collect();
    assert!(
        !seeds.is_empty(),
        "the migration chain is expected to carry a data-only seed migration"
    );
    let first_seed = seeds
        .iter()
        .map(|(version, _, _)| *version)
        .min()
        .expect("non-empty seed list");

    let mut pre_seed = comicpile_migrate::runner().set_target(Target::Version(first_seed - 1));
    pre_seed
        .run_async(client)
        .await
        .expect("apply the migrations below the seed");

    for (version, name, checksum) in &seeds {
        client
            .execute(
                "INSERT INTO public.refinery_schema_history \
                     (version, name, applied_on, checksum) \
                 VALUES ($1, $2, \
                     to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), $3)",
                &[version, name, checksum],
            )
            .await
            .unwrap_or_else(|error| {
                panic!("record seed migration {version} history row: {error:?}")
            });
    }

    let mut rest = comicpile_migrate::runner();
    if let Some(version) = before {
        assert!(
            version > first_seed,
            "the pre-migration template role must stop after the seed migration"
        );
        rest = rest.set_target(Target::Version(version - 1));
    }
    rest.run_async(client)
        .await
        .expect("apply the migrations above the seed");
}

/// Changes whenever a migration file, the runner, or the template role changes.
fn fingerprint(before: Option<i32>) -> u64 {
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
    before.hash(&mut hasher);
    hasher.finish()
}

async fn execute(admin: &Client, sql: String) {
    admin
        .batch_execute(&sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error:?}"));
}