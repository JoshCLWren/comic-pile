#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Deterministic DB-backed fixture coverage for the global CBL backfill migration,
//! exercised through the refinery migration runner (issue #6289).

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[allow(dead_code)] // only the migration list helpers are used here
#[path = "support/migration_scratch.rs"]
mod migration_scratch;

/// #7661 drops `snapshot_json`, which these fixtures write.
const DROP_JSON: i32 = 1798446560;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn assert_local_server(url: &str) {
    let rest = url
        .strip_prefix("postgresql://")
        .or_else(|| url.strip_prefix("postgres://"))
        .unwrap_or_else(|| panic!("MIGRATE_TEST_DATABASE_URL must be a postgres:// URL"));
    let (main, query) = rest.split_once('?').unwrap_or((rest, ""));
    let authority = main.split('/').next().unwrap_or("");
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let mut hosts: Vec<String> = hostport
        .split(',')
        .map(|h| match h.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or("").to_string(),
            None => h.rsplit_once(':').map_or(h, |(h, _)| h).to_string(),
        })
        .collect();
    for pair in query.split('&') {
        assert!(
            !pair.split('=').next().unwrap_or("").contains('%'),
            "REFUSING to run destructive migration tests: percent-encoded URL query keys are not allowed"
        );
        if let Some((key, value)) = pair.split_once('=') {
            if key == "host" || key == "hostaddr" {
                hosts = value.split(',').map(str::to_string).collect();
            }
        }
    }
    let local = |h: &String| {
        matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1")
            || h.starts_with('/')
            || h.starts_with("%2F")
    };
    assert!(
        !hosts.is_empty() && hosts.iter().all(local),
        "REFUSING to run destructive migration tests: MIGRATE_TEST_DATABASE_URL must point at a \
         local disposable Postgres (localhost/127.0.0.1/::1/unix socket)"
    );
}

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .expect("MIGRATE_TEST_DATABASE_URL is required for migration runner tests");
    assert_local_server(&url);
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
    /// Migrated to just before #7661. Both tests here use the migrations as
    /// unasserted setup.
    async fn create_migrated() -> Scratch {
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
        let url = with_database(&admin_url(), &name);
        let mut client = connect(&url).await.unwrap();
        let before =
            migration_scratch::migrations_before(&migration_scratch::real_migrations(), DROP_JSON);
        migration_scratch::run_migrations(
            &mut client,
            &migration_scratch::refinery_migrations(&before, None),
        )
        .await;
        Scratch { url, name }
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

#[tokio::test]
async fn global_cbl_migration_fixture_runs_after_refinery_migrations() {
    let db = Scratch::create_migrated().await;
    let client = db.client().await;
    client
        .batch_execute(include_str!(
            "../../roll-service/tests/fixtures/global_cbl/equivalent_user2_first.sql"
        ))
        .await
        .unwrap();
    client
        .batch_execute(include_str!(
            "../migrations/V13__global_cbl_backfill_identity_keys.sql"
        ))
        .await
        .unwrap();

    let authority = client
        .query_one(
            "SELECT authority_user_id, authority_custom_cbl_list_id \
             FROM public.global_cbl_definitions WHERE authority_custom_cbl_list_id=629001",
            &[],
        )
        .await
        .unwrap();
    let authority_user: i32 = authority.get(0);
    let authority_list: i32 = authority.get(1);
    assert_eq!((authority_user, authority_list), (1, 629001));

    let source_variants: i64 = client
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definitions \
             WHERE definition_key LIKE 'source_list:628981:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        source_variants, 2,
        "migration runner preserves source customization"
    );

    let unresolved_for_authority: i64 = client
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_unresolved_references r \
             JOIN public.global_cbl_definitions d ON d.id = r.definition_id \
             WHERE d.authority_custom_cbl_list_id = 629001 \
               AND r.series_name='Unmapped Series' AND r.issue_number='Unmapped'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        unresolved_for_authority, 1,
        "runner fixture retains unresolved comic evidence for the authoritative definition"
    );

    let unresolved_for_customized: i64 = client
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_unresolved_references r \
             JOIN public.global_cbl_definitions d ON d.id = r.definition_id \
             WHERE d.authority_custom_cbl_list_id = 629003 \
               AND r.series_name='Unmapped Series' AND r.issue_number='Unmapped'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        unresolved_for_customized, 1,
        "runner fixture retains unresolved comic evidence for the customized source definition"
    );

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn global_cbl_upgrade_reconciles_v12_keys_and_keeps_legacy_evidence() {
    let db = Scratch::create_migrated().await;
    let client = db.client().await;
    client
        .batch_execute(include_str!(
            "../../roll-service/tests/fixtures/global_cbl/equivalent_user2_first.sql"
        ))
        .await
        .unwrap();

    // Reproduce the deployed pre-V13 state: the already-applied V12 backfill
    // collapses the intentionally customized source copy and derives authored
    // keys from reader-local issue ids.
    client
        .batch_execute(include_str!(
            "../migrations/V12__global_cbl_definitions.sql"
        ))
        .await
        .unwrap();
    let v12_keys: Vec<String> = client
        .query(
            "SELECT definition_key FROM public.global_cbl_definitions ORDER BY definition_key",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        v12_keys.len(),
        3,
        "V12 collapses the customized source copy"
    );
    assert!(
        v12_keys.iter().any(|key| key == "source_list:628981"),
        "V12 used the bare source-list key: {v12_keys:?}"
    );

    client
        .batch_execute(include_str!(
            "../migrations/V13__global_cbl_backfill_identity_keys.sql"
        ))
        .await
        .unwrap();

    let definitions: Vec<(i32, String, i32, i32)> = client
        .query(
            "SELECT id, definition_key, authority_user_id, authority_custom_cbl_list_id \
             FROM public.global_cbl_definitions ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        definitions.len(),
        4,
        "customized source and distinct authored definitions stay separate"
    );
    assert!(
        definitions
            .iter()
            .all(|(_, key, _, _)| key != "source_list:628981"),
        "V12's bare source key must be retired: {definitions:?}"
    );
    let source_keys: Vec<&str> = definitions
        .iter()
        .filter(|(_, key, _, _)| key.starts_with("source_list:628981:"))
        .map(|(_, key, _, _)| key.as_str())
        .collect();
    assert_eq!(source_keys.len(), 2, "one authority and one customization");

    let customized = client
        .query_one(
            "SELECT mode::text, authority_user_id \
             FROM public.global_cbl_definitions WHERE authority_custom_cbl_list_id = 629003",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        (customized.get::<_, String>(0), customized.get::<_, i32>(1)),
        ("strict".to_string(), 628903),
        "the customized copy keeps its own definition and mode"
    );

    let adoptions: i64 = client
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_adoptions",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoptions, 5, "every legacy list keeps one adoption");

    let conflict = client
        .query_one(
            "SELECT winning_custom_cbl_list_id FROM public.global_cbl_definition_conflicts \
             WHERE losing_custom_cbl_list_id = 629002",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        conflict.get::<_, i32>(0),
        629001,
        "conflict evidence survives"
    );

    let snapshots: i64 = client
        .query_one(
            "SELECT count(*) FROM public.global_cbl_migration_snapshots",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(snapshots, 5, "snapshot evidence is retained");

    // Re-running the reconciliation is idempotent and keeps stable ids.
    let ids: Vec<i32> = definitions.iter().map(|(id, _, _, _)| *id).collect();
    client
        .batch_execute(include_str!(
            "../migrations/V13__global_cbl_backfill_identity_keys.sql"
        ))
        .await
        .unwrap();
    let rerun_ids: Vec<i32> = client
        .query(
            "SELECT id FROM public.global_cbl_definitions ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(rerun_ids, ids, "reconciled definition ids stay stable");

    drop(client);
    db.drop_database().await;
}
