#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Database tests for the refinery-backed migration runner. Each test creates
//! and drops its own scratch database on the server named by
//! `MIGRATE_TEST_DATABASE_URL`.

use comicpile_migrate::{
    connect, embedded_versions, needs_work, run, BASELINE_ALEMBIC_HEAD,
    BASELINE_SCHEMA_ALEMBIC_HEAD,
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

#[test]
fn embedded_migration_versions_are_unique_and_ordered() {
    let versions = embedded_versions();
    let mut unique = versions.clone();
    unique.sort_unstable();
    assert_eq!(
        versions, unique,
        "embedded migrations must be in version order"
    );
    unique.dedup();
    assert_eq!(
        versions, unique,
        "two migrations sharing a version fail at apply time on the PR merge ref"
    );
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
async fn fresh_database_gets_all_migrations_and_alembic_stamp() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied, report.adopted),
        (versions_after(0), vec![])
    );

    let stamp: String = client
        .query_one("SELECT version_num FROM public.alembic_version", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(stamp, BASELINE_ALEMBIC_HEAD);

    let recorded: i64 = client
        .query_one("SELECT count(*) FROM public.refinery_schema_history", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(recorded, embedded_versions().len() as i64);

    let threads: bool = client
        .query_one("SELECT to_regclass('public.threads') IS NOT NULL", &[])
        .await
        .unwrap()
        .get(0);
    assert!(threads);

    let queue_groups: bool = client
        .query_one(
            "SELECT to_regclass('public.queue_exclusion_groups') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(queue_groups, "V2 must create the queue-exclusion schema");

    let release_list_col: bool = client
        .query_one(
            "SELECT EXISTS (\
               SELECT 1 FROM information_schema.columns \
               WHERE table_schema = 'public' \
                 AND table_name = 'reading_plan_release_sources' \
                 AND column_name = 'custom_cbl_list_id'\
             )",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        release_list_col,
        "V3 must add custom_cbl_list_id to reading_plan_release_sources"
    );

    let alias_col: bool = client
        .query_one(
            "SELECT EXISTS (\
               SELECT 1 FROM information_schema.columns \
               WHERE table_schema = 'public' \
                 AND table_name = 'issues' \
                 AND column_name = 'issue_number_alias'\
             )",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(alias_col, "V5 must add issue_number_alias to issues");

    let repair_ledger: bool = client
        .query_one(
            "SELECT to_regclass('public.comicvine_metadata_refresh_requests') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !repair_ledger,
        "the ComicVine background repair ledger must be retired"
    );

    let again = run(&mut client).await.unwrap();
    assert_eq!((again.applied, again.adopted), (vec![], vec![]));
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn alembic_database_at_head_is_adopted_without_rerunning() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    alembic_managed_at_head(&client).await;
    client
        .batch_execute("CREATE TABLE public.adopt_preserved (marker int PRIMARY KEY)")
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO public.adopt_preserved (marker) VALUES (42)",
            &[],
        )
        .await
        .unwrap();

    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied, report.adopted),
        (versions_after(2), versions_through(2))
    );

    let recorded: bool = client
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM public.refinery_schema_history WHERE version = 2)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(recorded);

    let marker: i32 = client
        .query_one("SELECT marker FROM public.adopt_preserved", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(marker, 42, "adoption must preserve existing data");

    let again = run(&mut client).await.unwrap();
    assert_eq!((again.applied, again.adopted), (vec![], vec![]));
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn release_list_backfill_preserves_subscriptions_and_requires_unambiguous_same_owner_provenance(
) {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    alembic_managed_at_head(&client).await;
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (3874, 'release-owner'), (3875, 'other-owner');
             INSERT INTO threads
               (id, user_id, title, format, issues_remaining, queue_position, status)
             VALUES (387400, 3874, 'Release thread', 'Comic', 0, 1, 'active');
             INSERT INTO continuity_plans
               (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
             VALUES (387401, 3874, 'Unambiguous', 'informational', '[]'::json, '[]'::json, NOW(), NOW()),
                    (387402, 3874, 'Ambiguous', 'informational', '[]'::json, '[]'::json, NOW(), NOW()),
                    (387403, 3874, 'Unpaired', 'informational', '[]'::json, '[]'::json, NOW(), NOW()),
                    (387404, 3874, 'Foreign provenance', 'informational', '[]'::json, '[]'::json, NOW(), NOW()),
                     (387405, 3874, 'Mixed-owner provenance', 'informational', '[]'::json, '[]'::json, NOW(), NOW());
             INSERT INTO custom_cbl_lists
               (id, user_id, name, description, mode, created_at, updated_at)
             VALUES (387411, 3874, 'List A', NULL, 'loose', NOW(), NOW()),
                    (387412, 3874, 'List B', NULL, 'loose', NOW(), NOW()),
                    (387413, 3875, 'Foreign list', NULL, 'loose', NOW(), NOW());
             INSERT INTO reading_plan_sources (plan_id, raw_source_path, custom_cbl_list_id, recorded_at)
             VALUES (387401, 'custom-cbl:a', 387411, NOW()),
                    (387402, 'custom-cbl:a', 387411, NOW()),
                    (387402, 'custom-cbl:b', 387412, NOW()),
                    (387404, 'custom-cbl:foreign', 387413, NOW()),
                     (387405, 'custom-cbl:a', 387411, NOW()),
                     (387405, 'custom-cbl:foreign', 387413, NOW());
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (387420, 'comicvine', 'series', '4050-3874', '{}'::json, NOW(), NOW());
             INSERT INTO reading_plan_release_sources
               (id, plan_id, thread_id, external_identity_id, enabled, last_synced_at, created_at, updated_at)
             VALUES (387431, 387401, 387400, 387420, FALSE, '2024-01-02T03:04:05Z', '2023-01-01T00:00:00Z', '2023-01-02T00:00:00Z'),
                    (387432, 387402, 387400, 387420, TRUE, '2024-01-02T03:04:05Z', '2023-01-01T00:00:00Z', '2023-01-02T00:00:00Z'),
                    (387433, 387403, 387400, 387420, FALSE, '2024-01-02T03:04:05Z', '2023-01-01T00:00:00Z', '2023-01-02T00:00:00Z'),
                    (387434, 387404, 387400, 387420, TRUE, '2024-01-02T03:04:05Z', '2023-01-01T00:00:00Z', '2023-01-02T00:00:00Z'),
                     (387435, 387405, 387400, 387420, TRUE, '2024-01-02T03:04:05Z', '2023-01-01T00:00:00Z', '2023-01-02T00:00:00Z');",
        )
        .await
        .unwrap();

    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied, report.adopted),
        (versions_after(2), versions_through(2))
    );

    let rows = client
        .query(
            "SELECT id, custom_cbl_list_id, enabled, \
                    last_synced_at = '2024-01-02T03:04:05Z', \
                    created_at = '2023-01-01T00:00:00Z', \
                    updated_at = '2023-01-02T00:00:00Z' \
             FROM reading_plan_release_sources ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 5, "migration must preserve every subscription");
    let expected_ids = [387431, 387432, 387433, 387434, 387435];
    let expected_lists = [Some(387411), None, None, None, Some(387411)];
    let expected_enabled = [false, true, false, true, true];
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(row.get::<_, i32>(0), expected_ids[index]);
        assert_eq!(row.get::<_, Option<i32>>(1), expected_lists[index]);
        assert_eq!(row.get::<_, bool>(2), expected_enabled[index]);
        assert!(row.get::<_, bool>(3), "last_synced_at must be preserved");
        assert!(row.get::<_, bool>(4), "created_at must be preserved");
        assert!(row.get::<_, bool>(5), "updated_at must be preserved");
    }

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn alembic_database_at_baseline_head_adopts_baseline_and_runs_pending() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    alembic_managed_at_baseline(&client).await;

    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied, report.adopted),
        (versions_after(1), versions_through(1))
    );

    let queue_groups: bool = client
        .query_one(
            "SELECT to_regclass('public.queue_exclusion_groups') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        queue_groups,
        "the pending V2 migration must run after adoption"
    );

    let stamp: String = client
        .query_one("SELECT version_num FROM public.alembic_version", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        stamp, BASELINE_ALEMBIC_HEAD,
        "the old head must be moved forward"
    );

    let again = run(&mut client).await.unwrap();
    assert_eq!((again.applied, again.adopted), (vec![], vec![]));
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn alembic_database_at_another_revision_is_refused() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    alembic_managed_at_baseline(&client).await;
    client
        .batch_execute("UPDATE public.alembic_version SET version_num = 'zzzzzzzzzzzz'")
        .await
        .unwrap();
    let error = run(&mut client).await.unwrap_err();
    assert!(error.0.contains("zzzzzzzzzzzz"), "{error}");
    let tracked: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_tables WHERE tablename = 'refinery_schema_history'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(tracked, 0, "a refused run must leave no trace");
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn unmanaged_database_with_tables_is_refused() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    client
        .batch_execute("CREATE TABLE public.stray (id int)")
        .await
        .unwrap();
    let error = run(&mut client).await.unwrap_err();
    assert!(error.0.contains("unmanaged"), "{error}");
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn edited_applied_migration_is_refused() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();
    client
        .execute(
            "UPDATE public.refinery_schema_history SET checksum = 0 WHERE version = 1",
            &[],
        )
        .await
        .unwrap();
    let error = run(&mut client).await.unwrap_err();
    let msg = error.0.to_lowercase();
    assert!(
        msg.contains("divergent")
            || msg.contains("different")
            || msg.contains("checksum")
            || msg.contains("modified"),
        "expected checksum/divergence error, got: {error}"
    );
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn interrupted_fresh_setup_repairs_missing_alembic_stamp() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Simulate a crash after refinery recorded/applied the migrations but before
    // the Alembic head stamp was written.
    client
        .batch_execute("DELETE FROM public.alembic_version")
        .await
        .unwrap();

    let report = run(&mut client).await.unwrap();
    assert_eq!((report.applied, report.adopted), (vec![], vec![]));

    let stamp: String = client
        .query_one("SELECT version_num FROM public.alembic_version", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(stamp, BASELINE_ALEMBIC_HEAD);

    let recorded: bool = client
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM public.refinery_schema_history WHERE version = 1)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(recorded);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn alembic_baseline_with_stale_deferred_checks_is_repaired_before_stamp() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    client
        .batch_execute(include_str!("../migrations/V1__baseline.sql"))
        .await
        .unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    client
        .batch_execute(
            "ALTER TABLE public.issue_external_identity_mappings \
             DROP CONSTRAINT IF EXISTS ck_issue_external_identity_status; \
             ALTER TABLE public.issue_external_identity_mappings \
             ADD CONSTRAINT ck_issue_external_identity_status \
             CHECK (status IN ('unresolved', 'candidate', 'confirmed', 'rejected')); \
             ALTER TABLE public.thread_external_series_mappings \
             DROP CONSTRAINT IF EXISTS ck_thread_external_series_status; \
             ALTER TABLE public.thread_external_series_mappings \
             ADD CONSTRAINT ck_thread_external_series_status \
             CHECK (status IN ('unresolved', 'candidate', 'confirmed', 'rejected')); \
             INSERT INTO public.alembic_version (version_num) VALUES ('c44050000002');",
        )
        .await
        .unwrap();

    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied, report.adopted),
        (versions_after(1), versions_through(1))
    );

    let stamp: String = client
        .query_one("SELECT version_num FROM public.alembic_version", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(stamp, BASELINE_ALEMBIC_HEAD);

    let issue_check: String = client
        .query_one(
            "SELECT pg_get_constraintdef(c.oid) \
             FROM pg_constraint c \
             JOIN pg_class t ON t.oid = c.conrelid \
             WHERE t.relname = 'issue_external_identity_mappings' \
               AND c.conname = 'ck_issue_external_identity_status'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(issue_check.contains("deferred"), "{issue_check}");

    let thread_check: String = client
        .query_one(
            "SELECT pg_get_constraintdef(c.oid) \
             FROM pg_constraint c \
             JOIN pg_class t ON t.oid = c.conrelid \
             WHERE t.relname = 'thread_external_series_mappings' \
               AND c.conname = 'ck_thread_external_series_status'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(thread_check.contains("deferred"), "{thread_check}");

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn plan_refuses_divergent_applied_checksum() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();
    assert!(
        !needs_work(&mut client).await.unwrap(),
        "fully migrated db has no work"
    );
    client
        .execute(
            "UPDATE public.refinery_schema_history SET checksum = 0 WHERE version = 1",
            &[],
        )
        .await
        .unwrap();
    let error = needs_work(&mut client).await.unwrap_err();
    assert!(
        error.0.contains("divergent"),
        "expected divergence error, got: {error}"
    );
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn plan_refuses_unknown_applied_version() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();
    client
        .execute(
            "INSERT INTO public.refinery_schema_history (version, name, applied_on, checksum) \
             VALUES (999, 'from_a_newer_binary', '2026-11-20T00:00:00Z', '1')",
            &[],
        )
        .await
        .unwrap();
    let error = needs_work(&mut client).await.unwrap_err();
    assert!(
        error.0.contains("missing from this binary"),
        "expected unknown-version error, got: {error}"
    );
    drop(client);
    db.drop_database().await;
}

// ---------------------------------------------------------------------------
// Schema fixture drift guard (issue #4735)
//
// The committed fixture is a normalized pg_dump of the public schema produced
// by applying all embedded migrations to an empty database. The test fails when
// migrations and fixture diverge; regenerate with:
//
//   UPDATE_SCHEMA_FIXTURE=1 MIGRATE_TEST_DATABASE_URL=... \
//     cargo test -p comicpile-migrate --test runner schema_fixture -- --nocapture
// ---------------------------------------------------------------------------

fn fixture_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../roll-service/tests/fixtures/schema")
}

fn fixture_paths() -> Vec<std::path::PathBuf> {
    let dir = fixture_dir();
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read schema fixture dir {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("public_schema") && n.ends_with(".sql"))
        })
        .collect();
    paths.sort();
    if paths.is_empty() {
        paths.push(dir.join("public_schema.sql"));
    }
    paths
}

fn is_v12_global_mapping_unit(unit: &str) -> bool {
    [
        "comicvine_global_mappings",
        "comicvine_canonical_aliases",
        "comicvine_global_corrections",
        "comicvine_mapping_conflicts",
        "refresh_comicvine_global_mappings",
        "comicvine_global_mapping_coverage",
    ]
    .iter()
    .any(|name| {
        regex::Regex::new(&format!(r"\b{}\b", regex::escape(name)))
            .unwrap()
            .is_match(unit)
    })
}

fn pg_dump_schema(database_url: &str) -> String {
    let output = std::process::Command::new("pg_dump")
        .args([
            "--schema-only",
            "--no-owner",
            "--no-privileges",
            "--schema=public",
            "--dbname",
            database_url,
        ])
        .output()
        .unwrap_or_else(|error| panic!("failed to run pg_dump: {error}"));
    assert!(
        output.status.success(),
        "pg_dump failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("pg_dump output is utf-8")
}

/// Canonicalize the inline named `NOT NULL` form emitted by pg_dump 18+
/// (`col type CONSTRAINT name NOT NULL`) to the plain form used by older
/// clients and by the committed fixture (`col type NOT NULL`). PostgreSQL 18
/// added named NOT NULL constraints, so without this pass the same migrations
/// produce different normalized dumps depending on the pg_dump client version.
/// CHECK / FK / PK constraints are untouched because their name is not
/// immediately followed by `NOT NULL`.
fn strip_named_not_null_constraints(text: &str) -> String {
    let named_not_null_re =
        regex::Regex::new(r"(?i)\bCONSTRAINT\s+[A-Za-z_][A-Za-z0-9_]*\s+NOT\s+NULL\b").unwrap();
    named_not_null_re.replace_all(text, "NOT NULL").into_owned()
}

fn normalize_schema_dump(raw: &str) -> String {
    let set_re = regex::Regex::new(r"^SET\s+").unwrap();
    let set_config_re = regex::Regex::new(r"^SELECT pg_catalog\.set_config\(").unwrap();
    let ext_version_re = regex::Regex::new(
        r"(?i)(CREATE\s+EXTENSION\s+IF\s+NOT\s+EXISTS\s+\w+\s+WITH\s+SCHEMA\s+\w+)(?:\s+VERSION\s+[^;]+)?;",
    )
    .unwrap();
    let owner_comment_re = regex::Regex::new(r"Owner:\s*\S+").unwrap();
    let name_type_re = regex::Regex::new(r"--\s*Name:\s*([^;]+);\s*Type:\s*([^;]+);").unwrap();

    let mut filtered: Vec<String> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("SET ") || set_re.is_match(trimmed) {
            continue;
        }
        if set_config_re.is_match(trimmed) {
            continue;
        }
        if trimmed.starts_with("GRANT ") || trimmed.starts_with("REVOKE ") {
            continue;
        }
        if trimmed.starts_with("ALTER DEFAULT PRIVILEGES") {
            continue;
        }
        if trimmed.starts_with("\\restrict") || trimmed.starts_with("\\unrestrict") {
            continue;
        }
        if trimmed.starts_with("-- Dumped from database version")
            || trimmed.starts_with("-- Dumped by pg_dump version")
            || trimmed == "-- PostgreSQL database dump"
        {
            continue;
        }
        let mut owned = owner_comment_re.replace_all(line, "Owner: -").into_owned();
        if let Some(caps) = ext_version_re.captures(&owned) {
            let replacement = format!("{};", &caps[1]);
            owned = ext_version_re
                .replace(&owned, replacement.as_str())
                .into_owned();
        }
        owned = strip_named_not_null_constraints(&owned);
        filtered.push(owned);
    }

    let units = split_sql_units(&filtered.join("\n"));
    let mut kept: Vec<(String, String, String)> = Vec::new();
    for unit in units {
        let trimmed = unit.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_ignored_schema_unit(trimmed) {
            continue;
        }
        if trimmed.lines().all(|line| {
            let t = line.trim();
            t.is_empty() || t.starts_with("--")
        }) {
            continue;
        }
        let (kind, name) = name_type_key(trimmed, &name_type_re);
        kept.push((kind, name, trimmed.to_string()));
    }
    kept.sort();
    let mut out = kept
        .into_iter()
        .map(|(_, _, unit)| unit)
        .collect::<Vec<_>>()
        .join("\n\n");
    out.push('\n');
    out
}

#[test]
fn normalize_schema_dump_canonicalizes_pg18_named_not_null_constraints() {
    // pg_dump 18 emits named NOT NULL constraints inline using the SQL-standard
    // `col type CONSTRAINT name NOT NULL` form. The fixture uses the plain form.
    let pg18_dump = "\
-- Name: not_null_probe; Type: TABLE; Schema: public; Owner: postgres
--

CREATE TABLE public.not_null_probe (
    id integer CONSTRAINT not_null_probe_id_not_null NOT NULL,
    label text CONSTRAINT not_null_probe_label_not_null NOT NULL,
    CONSTRAINT ck_not_null_probe_shape CHECK ((id > 0))
);
";
    let normalized = normalize_schema_dump(pg18_dump);

    assert!(
        !normalized.contains("CONSTRAINT not_null_probe_id_not_null NOT NULL"),
        "named NOT NULL constraint must be canonicalized: {normalized}"
    );
    assert!(
        !normalized.contains("CONSTRAINT not_null_probe_label_not_null NOT NULL"),
        "named NOT NULL constraint must be canonicalized: {normalized}"
    );
    assert!(
        normalized.contains("id integer NOT NULL"),
        "plain NOT NULL column form expected: {normalized}"
    );
    assert!(
        normalized.contains("label text NOT NULL"),
        "plain NOT NULL column form expected: {normalized}"
    );
    assert!(
        normalized.contains("CONSTRAINT ck_not_null_probe_shape CHECK"),
        "named CHECK constraints must be preserved: {normalized}"
    );
}

fn is_ignored_schema_unit(unit: &str) -> bool {
    // Ignore migration-history tables and their owned objects deliberately.
    // Match SQL identifiers, not arbitrary substrings.
    let ident_re = regex::Regex::new(r"\b(refinery_schema_history|alembic_version)\b").unwrap();
    ident_re.is_match(unit)
}

fn name_type_key(unit: &str, name_type_re: &regex::Regex) -> (String, String) {
    if let Some(caps) = name_type_re.captures(unit) {
        return (
            caps.get(2).unwrap().as_str().trim().to_string(),
            caps.get(1).unwrap().as_str().trim().to_string(),
        );
    }
    for line in unit.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with("--") {
            return ("ZZZ".to_string(), trimmed.chars().take(120).collect());
        }
    }
    ("ZZZ".to_string(), String::new())
}

fn split_sql_units(sql: &str) -> Vec<String> {
    let mut units: Vec<String> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut dollar_tag: Option<String> = None;
    let mut in_single = false;

    for line in sql.lines() {
        if current.is_empty() && line.trim().is_empty() {
            continue;
        }
        current.push(line);
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if in_single {
                if bytes[i] == b'\'' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    in_single = false;
                }
                i += 1;
                continue;
            }
            if let Some(tag) = &dollar_tag {
                if line[i..].starts_with(tag.as_str()) {
                    i += tag.len();
                    dollar_tag = None;
                    continue;
                }
                i += 1;
                continue;
            }
            if bytes[i] == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
                break;
            }
            if bytes[i] == b'\'' {
                in_single = true;
                i += 1;
                continue;
            }
            if bytes[i] == b'$' {
                if let Some(tag) = parse_dollar_tag(&line[i..]) {
                    i += tag.len();
                    dollar_tag = Some(tag);
                    continue;
                }
            }
            i += 1;
        }
        if dollar_tag.is_none() && !in_single && line.trim_end().ends_with(';') {
            units.push(current.join("\n"));
            current.clear();
        }
    }
    if !current.is_empty() && current.iter().any(|line| !line.trim().is_empty()) {
        units.push(current.join("\n"));
    }
    units
}

fn parse_dollar_tag(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.first().copied()? != b'$' {
        return None;
    }
    if bytes.get(1).copied() == Some(b'$') {
        return Some("$$".to_string());
    }
    let mut end = 1usize;
    while end < bytes.len() {
        let b = bytes[end];
        let ok = b.is_ascii_alphanumeric() || b == b'_';
        if !ok {
            break;
        }
        end += 1;
    }
    if end > 1 && bytes.get(end).copied() == Some(b'$') {
        return Some(s[..=end].to_string());
    }
    None
}

fn normalized_migrated_schema(db: &Scratch) -> String {
    normalize_schema_dump(&pg_dump_schema(&db.url))
}

fn read_expected_fixture() -> String {
    let mut combined = String::new();
    for path in fixture_paths() {
        let raw = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "read schema fixture {}: {error}\n\
                 Regenerate with UPDATE_SCHEMA_FIXTURE=1 MIGRATE_TEST_DATABASE_URL=... \
                 cargo test -p comicpile-migrate --test runner schema_fixture -- --nocapture",
                path.display()
            )
        });
        combined.push_str(&strip_named_not_null_constraints(&raw));
        combined.push('\n');
    }
    normalize_schema_dump(&combined)
}

fn assert_schema_matches_fixture(actual: &str) {
    let dir = fixture_dir();
    let main_path = dir.join("public_schema.sql");
    let v12_path = dir.join("public_schema_v12_global_mappings.sql");
    if std::env::var_os("UPDATE_SCHEMA_FIXTURE").is_some() {
        std::fs::create_dir_all(&dir).unwrap();
        let units = split_sql_units(actual);
        let mut main_units: Vec<String> = Vec::new();
        let mut v12_units: Vec<String> = Vec::new();
        for unit in units {
            let trimmed = unit.trim().to_string();
            if trimmed.is_empty() {
                continue;
            }
            if is_v12_global_mapping_unit(&trimmed) {
                v12_units.push(trimmed);
            } else {
                main_units.push(trimmed);
            }
        }
        // Keep each fixture file under the repo file-size cap.
        let chunk_target = 1800usize;
        let mut main_chunks: Vec<Vec<String>> = vec![Vec::new()];
        let mut cur_lines = 0usize;
        for unit in main_units {
            let ulines = unit.lines().count() + 2;
            if cur_lines > 0 && cur_lines + ulines > chunk_target {
                main_chunks.push(Vec::new());
                cur_lines = 0;
            }
            cur_lines += ulines;
            main_chunks.last_mut().unwrap().push(unit);
        }
        // remove old part files
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
                    if n.starts_with("public_schema_part") && n.ends_with(".sql") {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
        }
        for (i, chunk) in main_chunks.iter().enumerate() {
            let p = if i == 0 {
                main_path.clone()
            } else {
                dir.join(format!("public_schema_part{}.sql", i + 1))
            };
            let mut out = chunk.join("\n\n");
            out.push('\n');
            std::fs::write(&p, out).unwrap();
            eprintln!("updated schema fixture at {}", p.display());
        }
        if v12_units.is_empty() {
            let _ = std::fs::remove_file(&v12_path);
        } else {
            let mut v12_out = v12_units.join("\n\n");
            v12_out.push('\n');
            std::fs::write(&v12_path, v12_out).unwrap();
            eprintln!("updated schema fixture at {}", v12_path.display());
        }
        return;
    }
    let expected = read_expected_fixture();
    if actual == expected {
        return;
    }
    let diff = first_diff_context(&expected, actual);
    panic!(
        "migrations and committed schema fixture diverged.\n\
         Fixtures: {}\n\
         Regenerate with UPDATE_SCHEMA_FIXTURE=1 MIGRATE_TEST_DATABASE_URL=... \
         cargo test -p comicpile-migrate --test runner schema_fixture -- --nocapture\n\n\
         {diff}",
        dir.display()
    );
}

fn first_diff_context(expected: &str, actual: &str) -> String {
    let exp: Vec<&str> = expected.lines().collect();
    let act: Vec<&str> = actual.lines().collect();
    let mut i = 0usize;
    while i < exp.len() && i < act.len() && exp[i] == act[i] {
        i += 1;
    }
    let start = i.saturating_sub(3);
    let end_exp = (i + 4).min(exp.len());
    let end_act = (i + 4).min(act.len());
    let mut out = format!("first difference around line {}\n", i + 1);
    out.push_str("--- expected fixture\n");
    for (n, line) in exp[start..end_exp].iter().enumerate() {
        out.push_str(&format!("{:>5} | {}\n", start + n + 1, line));
    }
    out.push_str("+++ actual migrated schema\n");
    for (n, line) in act[start..end_act].iter().enumerate() {
        out.push_str(&format!("{:>5} | {}\n", start + n + 1, line));
    }
    out
}

fn assert_schema_dump_rejects_mutation(mutated_dump: &str) {
    let expected = read_expected_fixture();
    let actual = normalize_schema_dump(mutated_dump);
    assert_ne!(
        actual, expected,
        "mutated schema should be detected as drift, but normalized dump matched fixture"
    );
}

#[tokio::test]
async fn schema_fixture_matches_migrations() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();
    drop(client);
    let actual = normalized_migrated_schema(&db);
    db.drop_database().await;
    assert_schema_matches_fixture(&actual);
}

#[tokio::test]
async fn schema_drift_check_detects_added_column_index_and_constraint() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Added column
    client
        .batch_execute("ALTER TABLE public.threads ADD COLUMN drift_probe_column text;")
        .await
        .unwrap();
    let with_column = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&with_column);
    client
        .batch_execute("ALTER TABLE public.threads DROP COLUMN drift_probe_column;")
        .await
        .unwrap();

    // Dropped index (drop an existing index from the migrated schema)
    client
        .batch_execute("DROP INDEX public.ix_thread_status;")
        .await
        .unwrap();
    let missing_index = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&missing_index);
    client
        .batch_execute("CREATE INDEX ix_thread_status ON public.threads USING btree (status);")
        .await
        .unwrap();

    // Added constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_drift_probe CHECK (char_length(title) > 0);",
        )
        .await
        .unwrap();
    let with_constraint = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&with_constraint);

    drop(client);
    db.drop_database().await;
}
