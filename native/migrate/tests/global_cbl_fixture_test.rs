#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Dedicated test for the global CBL migration fixture running after refinery migrations.
//! Issue #6289: Added as a small standalone test to avoid growing runner.rs past baseline.

use comicpile_migrate::{connect, embedded_versions, needs_work, run, BASELINE_ALEMBIC_HEAD, BASELINE_SCHEMA_ALEMBIC_HEAD};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn with_database(url: &str, database: &str) -> String {
    let (head, _) = url.rsplit_once('/').expect("URL has a database path");
    format!("{head}/{database}")
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_{}_{}",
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

    async fn client(&self) -> tokio_postgres::Client {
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

fn admin_url() -> String {
    std::env::var("MIGRATE_TEST_DATABASE_URL")
        .expect("MIGRATE_TEST_DATABASE_URL is required for migration runner tests")
}

fn versions_through(through: i32) -> Vec<i32> {
    embedded_versions()
        .into_iter()
        .filter(|version| *version <= through)
        .collect()
}

fn versions_after(after: i32) -> Vec<i32> {
    embedded_versions()
        .into_iter()
        .filter(|version| *version > after)
        .collect()
}

#[tokio::test]
async fn global_cbl_migration_fixture_runs_after_refinery_migrations() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();
    client
        .batch_execute(include_str!(
            "../../roll-service/tests/fixtures/global_cbl/equivalent_user2_first.sql"
        ))
        .await
        .unwrap();
    client
        .batch_execute(include_str!(
            "../migrations/V12__global_cbl_definitions.sql"
        ))
        .await
        .unwrap();

    let source_variants: i64 = client
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definitions WHERE definition_key LIKE 'source_list:628981:%'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(source_variants, 2, "migration runner preserves source customization");

    let authority_user: i32 = client
        .query_one(
            "SELECT authority_user_id FROM public.global_cbl_definitions WHERE authority_custom_cbl_list_id=629001",
            &[],
        )
        .await.unwrap();
    assert_eq!(authority_user, 1, "user 1 wins despite later insertion");

    // F1 fix: scope unresolved count to definition with authority_custom_cbl_list_id=629001
    let unresolved_629001: i64 = client
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_unresolved_references \
             WHERE definition_id = (SELECT id FROM public.global_cbl_definitions WHERE authority_custom_cbl_list_id=629001)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(unresolved_629001, 1, "authority definition retains unresolved comic evidence");

    // Also verify 629003 retaining its own unresolved row
    let unresolved_629003: i64 = client
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_unresolved_references \
             WHERE definition_id = (SELECT id FROM public.global_cbl_definitions WHERE authority_custom_cbl_list_id=629003)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(unresolved_629003, 1, "customized definition 629003 retains its own unresolved comic evidence");

    drop(client);
    db.drop_database().await;
}