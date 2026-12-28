#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Interleaved-landing proof for unversioned (`U<epoch-seconds>`) migrations.
//!
//! Refinery refuses a numbered migration whose version is at or below the
//! database's highest applied version, but applies an unversioned migration
//! whenever it lands. New migrations therefore carry a unique epoch-seconds
//! number instead of pre-allocating the next sequential version: two
//! independent branches land in either order with no renumbering. A
//! migration that depends on another still needs a later number than its
//! dependency, which the second half of the test pins down. Each test
//! creates and drops its own scratch database on the local disposable
//! server named by `MIGRATE_TEST_DATABASE_URL`, guarded by the shared P0
//! local-server check in `support/local_server.rs`.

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
            "migrate_test_u_{}_{}",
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

async fn has_table(client: &mut Client, table: &str) -> bool {
    let row = client
        .query_one("SELECT to_regclass($1) IS NOT NULL AS ok", &[&table])
        .await
        .unwrap();
    row.get::<_, bool>("ok")
}

#[tokio::test]
async fn unversioned_migrations_apply_in_any_landing_order() {
    use refinery::{Migration, Runner};

    let base =
        Migration::unapplied("V1__base", "CREATE TABLE u_base (id integer PRIMARY KEY);").unwrap();
    let earlier = Migration::unapplied(
        "U1790000000__earlier",
        "CREATE TABLE u_earlier (id integer PRIMARY KEY);",
    )
    .unwrap();
    let later = Migration::unapplied(
        "U1790000100__later",
        "CREATE TABLE u_later (id integer PRIMARY KEY);",
    )
    .unwrap();

    // The later-numbered migration lands first; the earlier-numbered one
    // landing afterwards still applies instead of being refused.
    let db = Scratch::create().await;
    let mut client = db.client().await;
    Runner::new(&[base.clone(), later.clone()])
        .run_async(&mut client)
        .await
        .unwrap();
    let report = Runner::new(&[base.clone(), earlier.clone(), later.clone()])
        .run_async(&mut client)
        .await
        .unwrap();
    assert_eq!(report.applied_migrations().len(), 1);
    assert_eq!(
        report.applied_migrations()[0].version(),
        earlier.version(),
        "only the late-landing earlier migration should have applied"
    );
    for table in ["u_base", "u_earlier", "u_later"] {
        assert!(has_table(&mut client, table).await, "{table} should exist");
    }
    drop(client);
    db.drop_database().await;

    // A dependent migration carrying an earlier number than its dependency
    // fails before the dependency exists; renumbered later, it applies.
    // Two statements: the first succeeds on its own, the second fails
    // because its dependency is missing. Refinery runs a migration's SQL
    // and its history insert in one transaction, so the failure must roll
    // the first statement back too — no partial application may remain.
    let dependent_sql = "CREATE TABLE u_dependent (id integer PRIMARY KEY); \
         CREATE TABLE u_dependent_probe (earlier_id integer REFERENCES u_earlier(id));";
    let dependent_early = Migration::unapplied("U1789999999__dependent", dependent_sql).unwrap();
    let dependent_early_version = dependent_early.version();
    let dependent_late = Migration::unapplied("U1790000200__dependent", dependent_sql).unwrap();
    let db = Scratch::create().await;
    let mut client = db.client().await;
    assert!(
        Runner::new(&[dependent_early])
            .run_async(&mut client)
            .await
            .is_err(),
        "a dependent migration must not apply before its dependency"
    );
    assert!(
        !has_table(&mut client, "u_dependent").await,
        "a failed migration must not leave its first statement applied"
    );
    assert!(
        !has_table(&mut client, "u_dependent_probe").await,
        "a failed migration must not leave any partial objects behind"
    );
    assert!(
        has_table(&mut client, "refinery_schema_history").await,
        "refinery creates its history table before applying migrations"
    );
    let recorded: bool = client
        .query_one(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM public.refinery_schema_history \
                 WHERE version = {dependent_early_version})"
            ),
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !recorded,
        "a failed migration must not record a history row for its version"
    );
    Runner::new(&[earlier, dependent_late])
        .run_async(&mut client)
        .await
        .unwrap();
    assert!(has_table(&mut client, "u_dependent").await);
    assert!(has_table(&mut client, "u_dependent_probe").await);
    drop(client);
    db.drop_database().await;
}

/// The repository's real migrations, sorted the way the runner applies
/// them, as `(version, filename stem, SQL)`.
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

/// The last numbered migration is the `V24` that predates the unversioned
/// regime (`native/migrate/README.md`). Anything above it must be `U`, because
/// a `V<n>` landing after an epoch-numbered migration is refused by refinery on
/// every database that already applied the higher number.
const LAST_NUMBERED_MIGRATION: i32 = 24;

#[test]
fn no_numbered_migration_is_added_after_the_unversioned_cutover() {
    let migrations = real_migrations();
    assert!(
        migrations
            .iter()
            .any(|(version, _, _)| *version == LAST_NUMBERED_MIGRATION),
        "V{LAST_NUMBERED_MIGRATION} is the historical numbered head"
    );
    for (version, name, _) in &migrations {
        if name.starts_with('V') {
            assert!(
                *version <= LAST_NUMBERED_MIGRATION,
                "{name} is a numbered migration above V{LAST_NUMBERED_MIGRATION}: refinery \
                 refuses it on a database whose highest applied migration is an epoch value. \
                 Rename it to U<epoch-seconds>__<slug>.sql"
            );
        } else {
            assert!(
                name.starts_with('U'),
                "{name} must be a U<epoch-seconds> migration"
            );
            assert!(
                *version > LAST_NUMBERED_MIGRATION,
                "{name} must sort above the numbered history"
            );
        }
    }
}

/// Incremental-upgrade pin: a database already at the current state (every
/// other migration applied, including the large-numbered `U` ones) still
/// applies the newest migration. This is the real late-landing case:
/// production has every other migration recorded and must apply the one that
/// just landed. The "numbered migration minted after the cutover becomes the
/// first `U`" hazard this test originally also covered is now enforced
/// structurally by `no_numbered_migration_is_added_after_the_unversioned_cutover`,
/// and replaying the chronologically oldest `U` migration on top of a schema a
/// later destructive migration legitimately changed is not a production path
/// (that old migration is already applied and refinery never re-runs it).
#[tokio::test]
async fn late_landing_migrations_apply_on_top_of_the_current_state() {
    let versions: Vec<i32> = real_migrations()
        .into_iter()
        .map(|(version, _, _)| version)
        .filter(|version| *version > LAST_NUMBERED_MIGRATION)
        .collect();
    let last = *versions.last().expect("an unversioned migration exists");
    assert_applies_after_current_state(last).await;
}

async fn assert_applies_after_current_state(version: i32) {
    use refinery::{Migration, Runner};

    let migrations = real_migrations();
    let prior: Vec<Migration> = migrations
        .iter()
        .filter(|(candidate, _, _)| *candidate != version)
        .map(|(_, name, sql)| Migration::unapplied(name, sql).unwrap())
        .collect();
    let all: Vec<Migration> = migrations
        .iter()
        .map(|(_, name, sql)| Migration::unapplied(name, sql).unwrap())
        .collect();

    let db = Scratch::create().await;
    let mut client = db.client().await;
    // The baseline migration resets `search_path`, so refinery's bookkeeping
    // table must be schema-qualified exactly as the production runner does it.
    let mut incremental = Runner::new(&prior);
    incremental.set_migration_table_name("public.refinery_schema_history");
    incremental.run_async(&mut client).await.unwrap();
    let mut full = Runner::new(&all);
    full.set_migration_table_name("public.refinery_schema_history");
    let report = full.run_async(&mut client).await.unwrap();
    assert_eq!(
        report.applied_migrations().len(),
        1,
        "only migration {version} should be pending on the incremental path"
    );
    assert_eq!(report.applied_migrations()[0].version(), version);
    drop(client);
    db.drop_database().await;
}
