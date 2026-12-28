#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for #3679: retire obsolete Reading Plan,
//! ContinuityRule, compiled-edge and legacy-placement storage while preserving
//! canonical reader data.

use comicpile_migrate::{
    connect, embedded_versions, run, BASELINE_ALEMBIC_HEAD, BASELINE_SCHEMA_ALEMBIC_HEAD,
};
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

static NEXT: AtomicU32 = AtomicU32::new(0);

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
        .or_else(|_| std::env::var("RUST_ROLL_TEST_DATABASE_URL"))
        .expect("MIGRATE_TEST_DATABASE_URL or RUST_ROLL_TEST_DATABASE_URL is required for migration runner tests");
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

async fn alembic_managed_at_head(client: &Client) {
    client
        .batch_execute(include_str!("../migrations/V1__baseline.sql"))
        .await
        .unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    client
        .batch_execute(include_str!("../migrations/V2__queue_exclusion_groups.sql"))
        .await
        .unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    client
        .execute(
            "INSERT INTO public.alembic_version (version_num) VALUES ($1)",
            &[&BASELINE_ALEMBIC_HEAD],
        )
        .await
        .unwrap();
    let _ = BASELINE_SCHEMA_ALEMBIC_HEAD;
}

async fn seed_fixture(client: &Client) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username, created_at)
            VALUES (7000, 'retire-owner', NOW());
            INSERT INTO public.threads
              (id, user_id, title, format, issues_remaining, queue_position, status, created_at)
            VALUES
              (7001, 7000, 'Retire Series', 'Comic', 3, 1, 'active', NOW()),
              (7002, 7000, 'Retire Side', 'Comic', 1, 2, 'active', NOW());
            INSERT INTO public.issues
              (id, thread_id, issue_number, status, read_at, created_at, position)
            VALUES
              (701001, 7001, '1', 'read', '2025-01-02T00:00:00Z', NOW(), 1),
              (701002, 7001, '2', 'unread', NULL, NOW(), 2),
              (701003, 7001, '3', 'unread', NULL, NOW(), 3),
              (701004, 7002, '1', 'unread', NULL, NOW(), 1);
            INSERT INTO public.events (id, type, "timestamp", user_id, thread_id, issue_id, rating)
            VALUES (702000, 'rate', '2025-01-02T00:00:00Z', 7000, 7001, 701001, 4.5);
            -- Two distinct same-name lists keep separate IDs, authored order,
            -- modes, holds and skips.
            INSERT INTO public.custom_cbl_lists
              (id, user_id, name, description, mode, created_at, updated_at)
            VALUES
              (700101, 7000, 'Absolute Universe', 'first authored definition', 'strict',
               '2025-01-01T00:00:00Z', '2025-01-03T00:00:00Z'),
              (700102, 7000, 'Absolute Universe', 'second authored definition', 'loose',
               '2025-01-01T00:00:00Z', '2025-01-03T00:00:00Z');
            INSERT INTO public.cbl_sources
              (id, repository, revision_sha, synced_at, created_at, updated_at)
            VALUES (700400, 'fixture/cbl', 'rev-retire-1', NOW(), NOW(), NOW());
            INSERT INTO public.cbl_source_lists
              (id, source_id, source_path, name, declared_issue_count, content_hash,
               revision_sha, active, created_at, updated_at)
            VALUES (700401, 700400, 'Fixture/Retire.cbl', 'Retire Source', 2,
                    'hash-retire-1', 'rev-retire-1', TRUE, NOW(), NOW());
            INSERT INTO public.custom_cbl_entries
              (id, list_id, issue_id, position, created_at, is_checkpoint, gate, skipped)
            VALUES
              (700111, 700101, 701002, 1, NOW(), FALSE, 'hold', TRUE),
              (700112, 700101, 701001, 2, NOW(), FALSE, 'none', FALSE),
              (700121, 700102, 701001, 1, NOW(), FALSE, 'none', FALSE),
              (700122, 700102, 701003, 2, NOW(), FALSE, 'after_previous', TRUE),
              (700123, 700102, 701004, 3, NOW(), FALSE, 'none', FALSE);
            INSERT INTO public.collection_exclusions
              (id, user_id, provider, external_volume_id, created_at)
            VALUES (700150, 7000, 'comicvine', 'excluded-volume', NOW());
            INSERT INTO public.tags
              (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
            VALUES (700201, 'RetireTag', 'retiretag', 'private', 7000, '#DC2626', NOW(), NOW());
            -- Explicit prerequisites remain; generated/compiled edges,
            -- including the canonical:rule-backfill: backfill prefix, are removed.
            INSERT INTO public.dependencies
              (id, created_at, source_issue_id, target_issue_id, note, origin, classification, provenance)
            VALUES
              (702001, NOW(), 701001, 701002, 'reader prerequisite', 'reader', NULL, NULL),
              (702002, NOW(), 701003, 701004, NULL, NULL, NULL, NULL),
              (702003, NOW(), 701002, 701004, 'semantic historical note', NULL, NULL, NULL),
              (702004, NOW(), 701001, 701003, 'converted edge', 'converted', 'A', 'generation evidence'),
              (702005, NOW(), 701002, 701003, 'cbl-order:source:fixture', NULL, NULL, NULL),
              (702006, NOW(), 701003, 701001, 'canonical:rule:42', NULL, NULL, NULL),
              (702007, NOW(), 701001, 701004, 'canonical:rule-backfill:legacy:7', NULL, NULL, NULL);
            -- Legacy Plan storage: two empty Plans, one bridged Plan, and one
            -- ambiguous bridge (same list reached by a second Plan with a
            -- stale legacy source label).
            INSERT INTO public.continuity_plans
              (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
            VALUES
              (703001, 7000, 'Empty A', 'informational', '[]', '[]', NOW(), NOW()),
              (703002, 7000, 'Empty B', 'informational', '[]', '[]', NOW(), NOW()),
              (703003, 7000, 'Bridged', 'strict_sequential', '[]', '[]', NOW(), NOW()),
              (703004, 7000, 'Ambiguous bridge', 'informational', '[]', '[]', NOW(), NOW());
            INSERT INTO public.reading_plan_issues
              (plan_id, occurrence_id, issue_id, lane_id, display_position, label)
            VALUES (703003, 'occ-1', 701001, 'main', 0, 'Legacy membership');
            INSERT INTO public.reading_plan_sources
              (id, plan_id, raw_source_path, custom_cbl_list_id, recorded_at)
            VALUES
              (703010, 703003, 'custom-cbl:700101', 700101, NOW()),
              (703012, 703004, 'custom-cbl:stale-old-label', 700101, NOW());
            INSERT INTO public.reading_plan_dependencies (plan_id, dependency_id, explanation)
            VALUES (703003, 702001, 'compiled link');
            INSERT INTO public.reading_plan_source_placements
              (id, plan_id, occurrence_id, plan_source_id, source_position)
            VALUES (703011, 703003, 'occ-1', 703010, 0);
            INSERT INTO public.continuity_rules
              (id, user_id, source_type, source_id, target_type, target_id,
               satisfaction_type, created_at, updated_at)
            VALUES (703020, 7000, 'issue', 701001, 'issue', 701002, 'item_read', NOW(), NOW());
            INSERT INTO public.continuity_rule_selected_members (id, rule_id, issue_id)
            VALUES (703021, 703020, 701001);
            INSERT INTO public.external_identities
              (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES (700301, 'comicvine', 'series', '4050-7001', '{}'::json, NOW(), NOW());
            -- Bridged subscription (unambiguous via its Plan's single list
            -- provenance) plus an unresolved empty-Plan-only row. V3 backfills
            -- the first to the canonical list; the detach stays NULL.
            INSERT INTO public.reading_plan_release_sources
              (id, plan_id, thread_id, external_identity_id,
               enabled, last_synced_at, created_at, updated_at)
            VALUES
              (703101, 703003, 7001, 700301, TRUE,
               '2025-02-03T04:05:06Z', '2025-01-01T00:00:00Z', '2025-01-05T00:00:00Z'),
              (703102, 703001, 7001, 700301, TRUE,
               NULL, '2025-01-01T00:00:00Z', '2025-01-06T00:00:00Z');
            INSERT INTO public.cbl_adoption_receipts
              (id, user_id, cbl_source_list_id, plan_id, request_fingerprint, created_at)
            VALUES (703201, 7000, 700401, 703003, 'fixture-fingerprint', NOW());
            INSERT INTO public.tag_assignments
              (id, tag_id, target_type, target_id, created_at)
            VALUES
              (703301, 700201, 'ReadingList', 700101, NOW()),
              (703302, 700201, 'ContinuityPlan', 703003, NOW()),
              (703303, 700201, 'Thread', 7001, NOW()),
              (703304, 700201, 'ContinuityPlan', 703004, NOW());
            "#,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn retirement_preserves_canonical_data_and_drops_obsolete_storage() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    alembic_managed_at_head(&client).await;
    seed_fixture(&client).await;
    // Bounded before/after inventory: lists, entries, dependencies,
    // release sources, plans, plan issues/sources, rules, tags, receipts.
    let before: String = client
        .query_one(
            "SELECT concat_ws(',', \
               (SELECT count(*) FROM custom_cbl_lists), \
               (SELECT count(*) FROM custom_cbl_entries), \
               (SELECT count(*) FROM dependencies), \
               (SELECT count(*) FROM reading_plan_release_sources), \
               (SELECT count(*) FROM continuity_plans), \
               (SELECT count(*) FROM reading_plan_issues), \
               (SELECT count(*) FROM reading_plan_sources), \
               (SELECT count(*) FROM continuity_rules), \
               (SELECT count(*) FROM tag_assignments), \
               (SELECT count(*) FROM cbl_adoption_receipts))",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(before, "2,5,7,2,4,1,2,1,4,1");
    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied, report.adopted),
        (versions_after(2), versions_through(2))
    );

    // Obsolete tables are gone.
    for table in [
        "reading_plan_source_placements",
        "reading_plan_dependencies",
        "reading_plan_issues",
        "reading_plan_sources",
        "reading_plan_release_sources",
        "continuity_rule_selected_members",
        "continuity_rules",
        "continuity_plans",
    ] {
        let exists: bool = client
            .query_one(
                "SELECT to_regclass($1) IS NOT NULL",
                &[&format!("public.{table}")],
            )
            .await
            .unwrap()
            .get(0);
        assert!(!exists, "{table} must be dropped");
    }

    // Legacy Plan columns are gone while canonical rows are preserved.
    for (table, column) in [("cbl_adoption_receipts", "plan_id")] {
        let exists: bool = client
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
                 WHERE table_schema = 'public' AND table_name = $1 AND column_name = $2)",
                &[&table, &column],
            )
            .await
            .unwrap()
            .get(0);
        assert!(!exists, "{table}.{column} must be dropped");
    }

    // Distinct same-name lists keep identity, order, modes, holds and skips.
    let lists = client
        .query(
            "SELECT id, name, mode FROM custom_cbl_lists ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(lists.len(), 2);
    assert_eq!(lists[0].get::<_, i32>(0), 700101);
    assert_eq!(lists[0].get::<_, String>(1), "Absolute Universe");
    assert_eq!(lists[0].get::<_, String>(2), "strict");
    assert_eq!(lists[1].get::<_, i32>(0), 700102);
    assert_eq!(lists[1].get::<_, String>(1), "Absolute Universe");
    assert_eq!(lists[1].get::<_, String>(2), "loose");

    let entries = client
        .query(
            "SELECT list_id, issue_id, position, gate, skipped \
             FROM custom_cbl_entries ORDER BY list_id, position",
            &[],
        )
        .await
        .unwrap();
    let got: Vec<(i32, i32, i32, String, bool)> = entries
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4)))
        .collect();
    assert_eq!(
        got,
        vec![
            (700101, 701002, 1, "hold".to_string(), true),
            (700101, 701001, 2, "none".to_string(), false),
            (700102, 701001, 1, "none".to_string(), false),
            (700102, 701003, 2, "after_previous".to_string(), true),
            (700102, 701004, 3, "none".to_string(), false),
        ]
    );

    // Read progress, ratings history and exclusions are untouched.
    let progress = client
        .query_one(
            "SELECT status, read_at::text FROM issues WHERE id = 701001",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(progress.get::<_, String>(0), "read");
    assert_eq!(
        progress.get::<_, Option<String>>(1).as_deref(),
        Some("2025-01-02 00:00:00+00")
    );
    let rating: Option<f64> = client
        .query_one("SELECT rating FROM events WHERE id = 702000", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(rating, Some(4.5));
    let exclusion: i64 = client
        .query_one(
            "SELECT count(*) FROM collection_exclusions WHERE id = 700150",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(exclusion, 1);

    // Explicit prerequisites stay; generated edges are removed.
    let deps = client
        .query("SELECT id FROM dependencies ORDER BY id", &[])
        .await
        .unwrap();
    let kept: Vec<i32> = deps.iter().map(|row| row.get(0)).collect();
    assert_eq!(kept, vec![702001, 702002, 702003]);

    // Canonical subscription is preserved as a thread follow; the detached
    // legacy row is gone and the retired table is dropped (#7406).
    let subscriptions = client
        .query(
            "SELECT thread_id, external_identity_id, append_list_id, enabled, \
                    last_synced_at = '2025-02-03T04:05:06Z', \
                    created_at = '2025-01-01T00:00:00Z', \
                    updated_at = '2025-01-05T00:00:00Z' \
             FROM thread_release_follows ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(subscriptions.len(), 1);
    let row = &subscriptions[0];
    assert_eq!(row.get::<_, i32>(0), 7001);
    assert_eq!(row.get::<_, i32>(1), 700301);
    assert_eq!(row.get::<_, Option<i32>>(2), Some(700101));
    assert!(row.get::<_, bool>(3));
    assert!(row.get::<_, bool>(4));
    assert!(row.get::<_, bool>(5));
    assert!(row.get::<_, bool>(6));
    let legacy_table: bool = client
        .query_one(
            "SELECT to_regclass('public.reading_plan_release_sources') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !legacy_table,
        "the retired Reading Plan release-source table must be dropped"
    );

    // Adoption receipt row survives without the legacy Plan column.
    let receipt: i64 = client
        .query_one(
            "SELECT count(*) FROM cbl_adoption_receipts WHERE id = 703201 AND user_id = 7000",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(receipt, 1);

    // Tags keep ReadingList and Thread assignments; ContinuityPlan rows go.
    let tags = client
        .query(
            "SELECT CASE WHEN issue_id IS NOT NULL THEN 'Issue' \
                    WHEN thread_id IS NOT NULL THEN 'Thread' \
                    ELSE 'ReadingList' END AS target_type, \
                    COALESCE(issue_id, thread_id, custom_cbl_list_id) AS target_id \
             FROM tag_assignments_arc WHERE tag_id = 700201 ORDER BY target_type, target_id",
            &[],
        )
        .await
        .unwrap();
    let got: Vec<(String, i32)> = tags.iter().map(|row| (row.get(0), row.get(1))).collect();
    assert_eq!(
        got,
        vec![
            ("ReadingList".to_string(), 700101),
            ("Thread".to_string(), 7001),
        ]
    );
    let tag_definitions: i64 = client
        .query_one("SELECT count(*) FROM tags WHERE id = 700201", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(tag_definitions, 1);

    // After counts over surviving canonical tables.
    let after: String = client
        .query_one(
            "SELECT concat_ws(',', \
               (SELECT count(*) FROM custom_cbl_lists), \
               (SELECT count(*) FROM custom_cbl_entries), \
               (SELECT count(*) FROM dependencies), \
               (SELECT count(*) FROM thread_release_follows), \
               (SELECT count(*) FROM tag_assignments_arc), \
               (SELECT count(*) FROM cbl_adoption_receipts), \
               (SELECT count(*) FROM collection_exclusions))",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(after, "2,5,3,1,2,1,1");
    // Recovery: re-running is a no-op and leaves the same canonical state.
    let again = run(&mut client).await.unwrap();
    assert_eq!((again.applied, again.adopted), (vec![], vec![]));
    drop(client);
    db.drop_database().await;
}
