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

    // #7406: the thread follow is copied from the one list-linked row only.
    let follows = client
        .query(
            "SELECT thread_id, external_identity_id, append_list_id, enabled \
             FROM thread_release_follows ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(follows.len(), 1);
    assert_eq!(follows[0].get::<_, i32>(0), 387600);
    assert_eq!(follows[0].get::<_, i32>(1), 387620);
    assert_eq!(follows[0].get::<_, Option<i32>>(2), Some(387611));
    assert!(follows[0].get::<_, bool>(3));

    let again = run(&mut client).await.unwrap();
    assert_eq!((again.applied, again.adopted), (vec![], vec![]));
    drop(client);
    db.drop_database().await;
}

/// #7406: subscriptions move to one follow per thread and volume. Several
/// lists following the same thread collapse to the enabled, most recently
/// updated row, keeping its list, stamp and enabled flag; a row whose list
/// belongs to another reader is not copied.
#[tokio::test]
async fn list_subscriptions_become_one_follow_per_thread_and_volume() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    alembic_managed_at_head(&client).await;
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (7406, 'follow-owner'), (7407, 'other-owner');
             INSERT INTO threads
               (id, user_id, title, format, issues_remaining, queue_position, status)
             VALUES (740600, 7406, 'Followed', 'Comic', 0, 1, 'active'),
                    (740601, 7406, 'Paused', 'Comic', 0, 2, 'active');
             INSERT INTO custom_cbl_lists
               (id, user_id, name, description, mode, created_at, updated_at)
             VALUES (740611, 7406, 'List A', NULL, 'loose', NOW(), NOW()),
                    (740612, 7406, 'List B', NULL, 'loose', NOW(), NOW()),
                    (740613, 7407, 'Foreign', NULL, 'loose', NOW(), NOW());
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (740620, 'comicvine', 'series', '4050-7406', '{}'::json, NOW(), NOW()),
                    (740621, 'comicvine', 'series', '4050-7407', '{}'::json, NOW(), NOW());",
        )
        .await
        .unwrap();
    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied, report.adopted),
        (versions_after(2), versions_through(2))
    );
    // Seed the pre-#7406 rows in their post-retirement shape (the legacy
    // plan_id column is already gone), then re-apply the copy exactly as
    // shipped.
    client
        .batch_execute(
            "DELETE FROM thread_release_follows;
             INSERT INTO reading_plan_release_sources
               (id, custom_cbl_list_id, thread_id, external_identity_id, enabled,
                last_synced_at, created_at, updated_at)
             VALUES (740631, 740611, 740600, 740620, FALSE, NULL,
                     '2026-01-01T00:00:00Z', '2026-03-01T00:00:00Z'),
                    (740632, 740612, 740600, 740620, TRUE, '2026-12-18T09:00:00Z',
                     '2026-01-02T00:00:00Z', '2026-02-01T00:00:00Z'),
                    (740633, 740611, 740601, 740621, FALSE, NULL,
                     '2026-01-03T00:00:00Z', '2026-01-03T00:00:00Z'),
                    (740634, 740613, 740601, 740620, TRUE, NULL,
                     '2026-01-04T00:00:00Z', '2026-01-04T00:00:00Z');",
        )
        .await
        .unwrap();
    let migration = include_str!("../migrations/U1797689922__thread_release_follows.sql");
    let copy = &migration[migration
        .find("INSERT INTO public.thread_release_follows")
        .expect("migration copies subscriptions")..];
    client.batch_execute(copy).await.unwrap();

    let follows = client
        .query(
            "SELECT thread_id, external_identity_id, append_list_id, enabled, \
                    last_synced_at IS NOT NULL \
             FROM thread_release_follows ORDER BY thread_id, external_identity_id",
            &[],
        )
        .await
        .unwrap();
    let got: Vec<(i32, i32, Option<i32>, bool, bool)> = follows
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4)))
        .collect();
    assert_eq!(
        got,
        vec![
            (740600, 740620, Some(740612), true, true),
            (740601, 740621, Some(740611), false, false),
        ]
    );
    drop(client);
    db.drop_database().await;
}
