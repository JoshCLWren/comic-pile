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

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/schema_dump.rs"]
mod schema_dump;
use schema_dump::{
    first_diff_context, normalize_schema_dump, pg_dump_schema, runnable_schema_dump,
};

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

    for relation in [
        "public.threads",
        "public.queue_exclusion_groups",
        "public.global_cbl_definitions",
        "public.global_cbl_definition_reconciliation_v",
    ] {
        let exists: bool = client
            .query_one("SELECT to_regclass($1) IS NOT NULL", &[&relation])
            .await
            .unwrap()
            .get(0);
        assert!(exists, "migration must create {relation}");
    }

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
// Schema determinism (derived expectation, no committed fixture)
//
// The expected schema is derived at test time: apply all embedded
// migrations to a scratch database, dump it, then restore dumps into
// fresh databases until the normalized dump is a fixed point (see the
// test for why one restore is not always textually stable). Migrations
// therefore produce a stable, restorable schema, and every new
// migration is included automatically. (A single committed golden dump
// was deleted for exactly that automation: every migration PR had to
// regenerate it and conflicted with every other migration PR. The owner
// accepted losing the reviewed golden diff.) Both dumps come from the
// same pg_dump binary in the same run, so client version skew cannot
// flake the comparison; normalization (in support/schema_dump.rs)
// canonicalizes the pg_dump 18 named NOT NULL form and ignores
// owner/grants/ordering and the migration-history tables.
// ---------------------------------------------------------------------------

fn normalized_schema(database_url: &str) -> String {
    normalize_schema_dump(&pg_dump_schema(database_url))
}

#[test]
fn normalize_schema_dump_canonicalizes_pg18_named_not_null_constraints() {
    // pg_dump 18 emits named NOT NULL constraints inline using the SQL-standard
    // `col type CONSTRAINT name NOT NULL` form; older clients emit the plain
    // form. Canonicalizing keeps both dumps in this comparison identical.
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

#[tokio::test]
async fn migrated_schema_dump_reaches_restore_fixed_point() {
    // Restore the dump into a fresh database and dump again, repeating
    // until the normalized dump stops changing (bounded). One restore is
    // not always a textual fixed point: PostgreSQL's deparser
    // canonicalizes a few forms on the first round trip — e.g. it drops
    // a redundant `::text[]` cast around a CHECK constraint's ARRAY
    // literal and adds an `AS text` alias in a view — so the migrations'
    // dump and the first restored dump can differ cosmetically while
    // describing the identical schema. The pg_dump form itself is the
    // canonical form: restoring it again reproduces it exactly, which is
    // the determinism property asserted here.
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();
    drop(client);
    let mut current_raw = pg_dump_schema(&db.url);
    db.drop_database().await;

    let mut current = normalize_schema_dump(&current_raw);
    let mut previous = String::new();
    for _ in 0..3 {
        let restored = Scratch::create().await;
        let client = restored.client().await;
        client
            .batch_execute(&runnable_schema_dump(&current_raw))
            .await
            .unwrap();
        drop(client);
        let next_raw = pg_dump_schema(&restored.url);
        restored.drop_database().await;
        let next = normalize_schema_dump(&next_raw);
        if next == current {
            return;
        }
        previous = current;
        current_raw = next_raw;
        current = next;
    }
    panic!(
        "migrated schema dump did not reach a restore fixed point within 3 iterations\n\n{}",
        first_diff_context(&previous, &current)
    );
}

#[tokio::test]
async fn derived_schema_comparison_detects_added_column_index_and_constraint() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();
    let baseline = normalized_schema(&db.url);

    // Added column
    client
        .batch_execute("ALTER TABLE public.threads ADD COLUMN drift_probe_column text;")
        .await
        .unwrap();
    assert_ne!(
        normalized_schema(&db.url),
        baseline,
        "an added column must change the derived schema dump"
    );
    client
        .batch_execute("ALTER TABLE public.threads DROP COLUMN drift_probe_column;")
        .await
        .unwrap();

    // Dropped index (drop an existing index from the migrated schema)
    client
        .batch_execute("DROP INDEX public.ix_thread_status;")
        .await
        .unwrap();
    assert_ne!(
        normalized_schema(&db.url),
        baseline,
        "a dropped index must change the derived schema dump"
    );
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
    assert_ne!(
        normalized_schema(&db.url),
        baseline,
        "an added constraint must change the derived schema dump"
    );

    drop(client);
    db.drop_database().await;
}
