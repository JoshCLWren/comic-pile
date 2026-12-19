#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the release-subscription list-ownership
//! migration (U1797214202, PR #6726) through final storage retirement
//! (#3679): duplicate (list, thread, volume) rows produced by the V3 backfill
//! keep one canonical list link, detached legacy-only rows are removed, and
//! the legacy plan_id column is gone. Split out of `runner.rs` so that file
//! stays within its ratcheted size cap.

use comicpile_migrate::{
    connect, embedded_versions, run, BASELINE_ALEMBIC_HEAD, BASELINE_SCHEMA_ALEMBIC_HEAD,
};
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// Migration versions at or below `through`, adopted from Alembic-managed DBs.
fn versions_through(through: i32) -> Vec<i32> {
    embedded_versions()
        .into_iter()
        .filter(|version| *version <= through)
        .collect()
}

/// Migration versions above `after`, applied by the Rust runner.
fn versions_after(after: i32) -> Vec<i32> {
    embedded_versions()
        .into_iter()
        .filter(|version| *version > after)
        .collect()
}

/// P0 guard (2026-11-18 production wipe): this harness creates and drops
/// databases, so the server must be local. It connects to a server-level
/// database (for example `/postgres`) and only ever drops `migrate_test_*`
/// databases it created itself, hence the host-only check.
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
        // The driver percent-decodes keys; refuse encoded keys outright.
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

/// Simulate an Alembic-managed database at the baseline schema head: only the
/// V1 baseline schema is present.
async fn alembic_managed_at_baseline(client: &Client) {
    client
        .batch_execute(include_str!("../migrations/V1__baseline.sql"))
        .await
        .unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    client
        .execute(
            "INSERT INTO public.alembic_version (version_num) VALUES ($1)",
            &[&BASELINE_SCHEMA_ALEMBIC_HEAD],
        )
        .await
        .unwrap();
}

/// Simulate an Alembic-managed database at the current head: both migration
/// schemas are present.
async fn alembic_managed_at_head(client: &Client) {
    alembic_managed_at_baseline(client).await;
    client
        .batch_execute(include_str!("../migrations/V2__queue_exclusion_groups.sql"))
        .await
        .unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    client
        .execute(
            "UPDATE public.alembic_version SET version_num = $1",
            &[&BASELINE_ALEMBIC_HEAD],
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn release_list_duplicate_subscriptions_keep_one_list_and_preserve_detached_provenance() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    alembic_managed_at_head(&client).await;
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (3876, 'duplicate-owner');
             INSERT INTO threads
               (id, user_id, title, format, issues_remaining, queue_position, status)
             VALUES (387600, 3876, 'Duplicate thread', 'Comic', 0, 1, 'active');
             INSERT INTO custom_cbl_lists
               (id, user_id, name, description, mode, created_at, updated_at)
             VALUES (387611, 3876, 'Shared list', NULL, 'loose', NOW(), NOW());
             INSERT INTO continuity_plans
               (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
             VALUES (387601, 3876, 'Plan one', 'informational', '[]'::json, '[]'::json, NOW(), NOW()),
                    (387602, 3876, 'Plan two', 'informational', '[]'::json, '[]'::json, NOW(), NOW()),
                    (387603, 3876, 'Plan three', 'informational', '[]'::json, '[]'::json, NOW(), NOW());
             INSERT INTO reading_plan_sources (plan_id, raw_source_path, custom_cbl_list_id, recorded_at)
             VALUES (387601, 'custom-cbl:a', 387611, NOW()),
                    (387602, 'custom-cbl:a', 387611, NOW()),
                    (387603, 'custom-cbl:a', 387611, NOW());
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (387620, 'comicvine', 'series', '4050-3876', '{}'::json, NOW(), NOW());
             INSERT INTO reading_plan_release_sources
               (id, plan_id, thread_id, external_identity_id, enabled, last_synced_at, created_at, updated_at)
             VALUES (387631, 387601, 387600, 387620, TRUE, NULL, '2023-01-01T00:00:00Z', '2023-01-03T00:00:00Z'),
                    (387632, 387602, 387600, 387620, TRUE, NULL, '2023-01-01T00:00:00Z', '2023-01-04T00:00:00Z'),
                    (387633, 387603, 387600, 387620, FALSE, NULL, '2023-01-01T00:00:00Z', '2023-01-05T00:00:00Z');",
        )
        .await
        .unwrap();

    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied, report.adopted),
        (versions_after(2), versions_through(2))
    );

    // V3 links every row through its plan, the Reading List ownership
    // migration keeps the enabled, most recently updated row on the list and
    // detaches the duplicates, then final storage retirement removes detached
    // legacy-only rows and the legacy plan_id column.
    let rows = client
        .query(
            "SELECT id, custom_cbl_list_id, enabled \
             FROM reading_plan_release_sources ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rows.len(),
        1,
        "only the canonical list-owned subscription survives"
    );
    assert_eq!(rows[0].get::<_, i32>(0), 387632);
    assert_eq!(rows[0].get::<_, Option<i32>>(1), Some(387611));
    assert!(rows[0].get::<_, bool>(2));
    let plan_column: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
             WHERE table_schema = 'public' \
               AND table_name = 'reading_plan_release_sources' \
               AND column_name = 'plan_id')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!plan_column, "legacy plan_id column must be dropped");

    let unique_index: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_indexes \
             WHERE schemaname = 'public' \
               AND indexname = 'uq_release_source_once_per_list_thread_volume')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        unique_index,
        "the ownership migration must allow one subscription per list, thread and volume"
    );

    let again = run(&mut client).await.unwrap();
    assert_eq!((again.applied, again.adopted), (vec![], vec![]));
    drop(client);
    db.drop_database().await;
}
