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
//! server named by `MIGRATE_TEST_DATABASE_URL` (the same safety rule as
//! `tests/runner.rs`).

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .expect("MIGRATE_TEST_DATABASE_URL is required for migration runner tests");
    let rest = url
        .strip_prefix("postgresql://")
        .or_else(|| url.strip_prefix("postgres://"))
        .unwrap_or_else(|| panic!("MIGRATE_TEST_DATABASE_URL must be a postgres:// URL"));
    let authority = rest.split('/').next().unwrap_or("");
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = hostport
        .split(',')
        .next()
        .unwrap_or("")
        .rsplit_once(':')
        .map_or(hostport, |(h, _)| h);
    let local = matches!(host, "localhost" | "127.0.0.1" | "::1") || host.starts_with('/');
    assert!(
        local,
        "REFUSING to run destructive migration tests: MIGRATE_TEST_DATABASE_URL must \
         point at a local disposable Postgres (localhost/127.0.0.1/::1/unix socket)"
    );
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
