#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the tag target migration (U1797322897, #6509)
//! through final storage retirement (#3679): legacy ContinuityPlan
//! assignments move to the one bridged canonical Reading List, ambiguous
//! duplicates collapse to the earliest assignment, and the remaining
//! unbridged legacy rows are removed with their Plan storage.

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

#[tokio::test]
async fn legacy_plan_tags_move_to_the_one_bridged_reading_list() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    alembic_managed_at_head(&client).await;
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (6509, 'tag-owner');
             INSERT INTO threads
               (id, user_id, title, format, issues_remaining, queue_position, status, created_at)
             VALUES (650900, 6509, 'Tag thread', 'Comic', 0, 1, 'active', now());
             INSERT INTO custom_cbl_lists
               (id, user_id, name, mode, created_at, updated_at)
             VALUES (650911, 6509, 'Canonical list', 'loose', NOW(), NOW()),
                    (650912, 6509, 'Other list', 'loose', NOW(), NOW());
             INSERT INTO continuity_plans
               (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
             VALUES (650901, 6509, 'Bridged plan', 'informational', '[]'::json, '[]'::json, NOW(), NOW()),
                    (650902, 6509, 'Second bridged plan', 'informational', '[]'::json, '[]'::json, NOW(), NOW()),
                    (650903, 6509, 'Unbridged plan', 'informational', '[]'::json, '[]'::json, NOW(), NOW()),
                    (650904, 6509, 'Ambiguous plan', 'informational', '[]'::json, '[]'::json, NOW(), NOW());
             INSERT INTO reading_plan_sources (plan_id, raw_source_path, custom_cbl_list_id, recorded_at)
             VALUES (650901, 'custom-cbl:a', 650911, NOW()),
                    (650902, 'custom-cbl:a', 650911, NOW()),
                    (650904, 'custom-cbl:a', 650911, NOW()),
                    (650904, 'custom-cbl:b', 650912, NOW());
             INSERT INTO tags (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES (650920, 'Ultimate', 'ultimate', 'private', 6509, '#DC2626', NOW(), NOW()),
                    (650921, 'Present', 'present', 'private', 6509, '#DC2626', NOW(), NOW());
             INSERT INTO tag_assignments (id, tag_id, target_type, target_id, created_at)
             VALUES (650931, 650921, 'ReadingList', 650911, '2026-01-03T00:00:00Z'),
                    (650932, 650921, 'ContinuityPlan', 650901, '2026-01-01T00:00:00Z'),
                    (650933, 650921, 'ContinuityPlan', 650902, '2026-01-02T00:00:00Z');
             INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at)
             VALUES (650920, 'ContinuityPlan', 650902, '2026-01-02T00:00:00Z'),
                    (650920, 'ContinuityPlan', 650901, '2026-01-01T00:00:00Z'),
                    (650920, 'ContinuityPlan', 650903, '2026-01-03T00:00:00Z'),
                    (650920, 'ContinuityPlan', 650904, '2026-01-04T00:00:00Z'),
                    (650920, 'Thread', 650900, '2026-01-05T00:00:00Z');",
        )
        .await
        .unwrap();

    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied, report.adopted),
        (versions_after(2), versions_through(2))
    );

    // The two bridged plans collapse to one ReadingList assignment (the
    // earliest); final storage retirement removes the remaining historical
    // ContinuityPlan assignments, and the thread assignment is untouched.
    let rows = client
        .query(
            "SELECT CASE WHEN issue_id IS NOT NULL THEN 'Issue'
                        WHEN thread_id IS NOT NULL THEN 'Thread'
                        ELSE 'ReadingList' END AS target_type,                     COALESCE(issue_id, thread_id, custom_cbl_list_id) AS target_id,                     created_at::text \
             FROM tag_assignments_arc WHERE tag_id = 650920 ORDER BY created_at, target_id",
            &[],
        )
        .await
        .unwrap();
    let got: Vec<(String, i32)> = rows
        .iter()
        .map(|row| (row.get::<_, String>(0), row.get::<_, i32>(1)))
        .collect();
    assert_eq!(
        got,
        vec![
            ("ReadingList".to_string(), 650911),
            ("Thread".to_string(), 650900),
        ]
    );

    // Preserve the canonical row's identity but keep the earliest assignment date.
    let canonical = client
        .query_one(
            "SELECT id,
                    CASE WHEN issue_id IS NOT NULL THEN 'Issue'
                         WHEN thread_id IS NOT NULL THEN 'Thread'
                         ELSE 'ReadingList' END AS target_type,
                    COALESCE(issue_id, thread_id, custom_cbl_list_id) AS target_id,
                    created_at = '2026-01-01T00:00:00Z'::timestamptz
             FROM tag_assignments_arc WHERE tag_id = 650921",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(canonical.get::<_, i32>(0), 650931);
    assert_eq!(canonical.get::<_, String>(1), "ReadingList");
    assert_eq!(canonical.get::<_, i32>(2), 650911);
    assert!(canonical.get::<_, bool>(3));

    db.drop_database().await;
}
