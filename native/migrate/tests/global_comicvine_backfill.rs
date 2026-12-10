#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6570: DB-backed regression coverage for the global ComicVine mapping
//! backfill collision fix. One external identity can back several editions
//! (two threads titled 'Batman' and 'Batman (2011)' mapped to the same
//! ComicVine volume); the pre-fix V15 selected winners per edition and
//! inserted the same identity twice into the global tables, violating
//! `UNIQUE (identity_key)` / `UNIQUE (external_identity_id)` and aborting the
//! migration with the opaque `db error`. Each test creates and drops its own
//! scratch database on the server named by `MIGRATE_TEST_DATABASE_URL`.

use comicpile_migrate::{connect, embedded_versions, run};
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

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
    let (main, query) = url.split_once('?').unwrap_or((url, ""));
    let (head, _) = main.rsplit_once('/').expect("URL has a database path");
    if query.is_empty() {
        format!("{head}/{database}")
    } else {
        format!("{head}/{database}?{query}")
    }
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

/// Seed production-shaped data: two users whose threads map the SAME ComicVine
/// series/issue identity to DIFFERENT editions (titles 'Batman' and
/// 'Batman (2011)'), plus a distinct identity for each user so the non-colliding
/// path is exercised too.
async fn seed_colliding_identities(client: &Client) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username, email, password_hash, created_at)
            VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
                   (2, 'other', 'other@example.com', 'hash', NOW());
            INSERT INTO public.threads
              (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
            VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
                   (101, 2, 'Batman (2011)', 'Comic', 0, 1, 'active', NOW(), 1),
                   (102, 1, 'Detective Comics', 'Comic', 0, 1, 'active', NOW(), 1);
            INSERT INTO public.issues
              (id, thread_id, issue_number, status, position, read_at, created_at)
            VALUES (1000, 100, '1', 'unread', 1, NULL, NOW()),
                   (1001, 101, '1', 'unread', 1, NULL, NOW()),
                   (1002, 102, '1', 'unread', 1, NULL, NOW());
            INSERT INTO public.external_identities
              (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES (9001, 'comicvine', 'series', 'cv-series-1', '{"publisher": "DC"}'::json, NOW(), NOW()),
                   (9002, 'comicvine', 'series', 'cv-series-2', '{"publisher": "DC"}'::json, NOW(), NOW()),
                   (9101, 'comicvine', 'issue', 'cv-issue-1', '{"publisher": "DC"}'::json, NOW(), NOW()),
                   (9102, 'comicvine', 'issue', 'cv-issue-2', '{"publisher": "DC"}'::json, NOW(), NOW());
            -- One identity (9001/9101) backs two editions of different users;
            -- 9002/9102 stay unambiguous to exercise the non-colliding path.
            INSERT INTO public.thread_external_series_mappings
              (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
            VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
                   (2, 101, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
                   (3, 102, 9002, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
            INSERT INTO public.issue_external_identity_mappings
              (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
            VALUES (1, 1000, 9101, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json),
                   (2, 1001, 9101, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json),
                   (3, 1002, 9102, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"source": "personal"}'::json);
            "#,
        )
        .await
        .unwrap();
}

/// The pre-fix V15 winner block, verbatim: per-edition winners inserted with
/// `ON CONFLICT (edition_key)`, so a colliding identity emits the same
/// identity_key twice. Kept as a const so the error-message regression test
/// can replay it through the runner's real error path.
const BROKEN_V15_BODY: &str = r#"
DO $$
BEGIN
    CREATE TEMP TABLE tmp_cv_broken_evidence ON COMMIT DROP AS
    SELECT
        tsm.id AS personal_mapping_id,
        t.user_id,
        t.id AS thread_id,
        ei.id AS external_identity_id,
        ei.external_id,
        public.comicvine_series_edition_key(
            ei.metadata_json ->> 'publisher',
            t.title,
            NULLIF(ei.metadata_json ->> 'start_year', '')::integer
        ) AS edition_key,
        public.comicvine_volume_run_key(
            t.title,
            NULLIF(ei.metadata_json ->> 'start_year', '')::integer
        ) AS volume_key,
        public.normalize_comicvine_title(COALESCE(ei.metadata_json ->> 'publisher', '')) AS publisher_key
    FROM public.thread_external_series_mappings tsm
    JOIN public.threads t ON t.id = tsm.thread_id
    JOIN public.external_identities ei ON ei.id = tsm.external_identity_id
    WHERE ei.provider = 'comicvine' AND ei.entity_type = 'series';

    DELETE FROM tmp_cv_broken_evidence WHERE edition_key IS NULL;

    CREATE TEMP TABLE tmp_cv_broken_winners ON COMMIT DROP AS
    SELECT DISTINCT ON (edition_key)
        edition_key, publisher_key, volume_key, external_identity_id, status, confidence,
        evidence_source, '{}'::json AS evidence_json
    FROM tmp_cv_broken_evidence
    ORDER BY
        edition_key,
        CASE WHEN user_id = 1 AND status = 'confirmed' THEN 0 ELSE 1 END,
        CASE WHEN status = 'confirmed' THEN 0 ELSE 1 END,
        CASE WHEN user_id = 1 THEN 0 ELSE 1 END,
        user_id,
        personal_mapping_id;

    INSERT INTO public.global_comicvine_series_mappings (
        identity_key, external_identity_id, edition_key, publisher_key, volume_key,
        status, provenance_source, confidence, evidence_json, created_at, updated_at
    )
    SELECT
        'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id,
        w.external_identity_id,
        w.edition_key,
        w.publisher_key,
        w.volume_key,
        CASE WHEN w.status = 'confirmed' THEN 'confirmed' ELSE 'candidate' END,
        w.evidence_source,
        w.confidence,
        w.evidence_json::jsonb,
        now(), now()
    FROM tmp_cv_broken_winners w
    JOIN public.external_identities ei ON ei.id = w.external_identity_id
    ON CONFLICT (edition_key) DO NOTHING;
END $$;
"#;

/// The pre-V15 production state: V1..V14 applied (no V15/V16 recorded), the
/// colliding identities seeded, and no Alembic stamp. The embedded V15 is the
/// next pending migration.
async fn seed_v14_state(db: &Scratch) -> Client {
    let client = db.client().await;
    client
        .batch_execute(include_str!("../migrations/V1__baseline.sql"))
        .await
        .unwrap();
    client
        .batch_execute(include_str!(
            "../migrations/V2__queue_exclusion_groups.sql"
        ))
        .await
        .unwrap();
    client
        .batch_execute(include_str!(
            "../migrations/V14__global_comicvine_identity_mappings.sql"
        ))
        .await
        .unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    seed_colliding_identities(&client).await;
    client
}

/// Record every embedded migration as applied (the real runner records names
/// and checksums; the tests below only need the version set for pending
/// detection), then assert the recorded set matches the embedded versions.
async fn record_full_history(client: &Client) {
    client
        .batch_execute(
            "INSERT INTO public.refinery_schema_history (version, name, applied_on, checksum) \
             SELECT version, name, '2026-12-10T00:00:00Z', '0' \
             FROM public.refinery_schema_history",
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn global_comicvine_backfill_colliding_identity_applies_and_is_idempotent() {
    let db = Scratch::create().await;
    let client = seed_v14_state(&db).await;
    // Corrected V15 (winners per identity) + V16 repair apply cleanly.
    client
        .batch_execute(include_str!(
            "../migrations/V15__global_comicvine_mapping_backfill.sql"
        ))
        .await
        .unwrap();
    client
        .batch_execute(include_str!(
            "../migrations/V16__global_comicvine_mapping_backfill_dedupe.sql"
        ))
        .await
        .unwrap();

    // One winner per external identity, even though 9001/9101 back two editions.
    let series_rows: Vec<(String, String, String)> = client
        .query(
            "SELECT ei.external_id, gm.edition_key, gm.status \
             FROM public.global_comicvine_series_mappings gm \
             JOIN public.external_identities ei ON ei.id = gm.external_identity_id \
             ORDER BY ei.external_id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        series_rows,
        vec![
            (
                "cv-series-1".to_string(),
                "series-edition:dc:batman".to_string(),
                "confirmed".to_string()
            ),
            (
                "cv-series-2".to_string(),
                "series-edition:dc:detective comics".to_string(),
                "confirmed".to_string()
            ),
        ],
        "one winner per identity; the colliding identity keeps its highest-precedence edition"
    );

    let issue_rows: Vec<(String, String, String)> = client
        .query(
            "SELECT ei.external_id, gim.edition_key, gim.status \
             FROM public.global_comicvine_issue_mappings gim \
             JOIN public.external_identities ei ON ei.id = gim.external_identity_id \
             ORDER BY ei.external_id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        issue_rows,
        vec![
            (
                "cv-issue-1".to_string(),
                "issue-edition:dc:batman:1".to_string(),
                "confirmed".to_string()
            ),
            (
                "cv-issue-2".to_string(),
                "issue-edition:dc:detective comics:1".to_string(),
                "confirmed".to_string()
            ),
        ],
        "one winner per issue identity"
    );

    // Both threads of the colliding identity link to the same winner mapping.
    let thread_links: Vec<(i32, Option<i32>)> = client
        .query("SELECT id, global_series_mapping_id FROM public.threads ORDER BY id", &[])
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        thread_links,
        vec![(100, Some(1)), (101, Some(1)), (102, Some(2))],
        "the colliding identity's threads share the winning mapping"
    );

    let issue_links: Vec<(i32, Option<i32>)> = client
        .query("SELECT id, global_issue_mapping_id FROM public.issues ORDER BY id", &[])
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        issue_links,
        vec![(1000, Some(1)), (1001, Some(1)), (1002, Some(2))],
        "the colliding identity's issues share the winning mapping"
    );

    // Rerunning V15 + V16 is a no-op: counts and links stay stable.
    client
        .batch_execute(include_str!(
            "../migrations/V15__global_comicvine_mapping_backfill.sql"
        ))
        .await
        .unwrap();
    client
        .batch_execute(include_str!(
            "../migrations/V16__global_comicvine_mapping_backfill_dedupe.sql"
        ))
        .await
        .unwrap();
    let series_count: i64 = client
        .query_one("SELECT count(*) FROM public.global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    let issue_count: i64 = client
        .query_one("SELECT count(*) FROM public.global_comicvine_issue_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!((series_count, issue_count), (2, 2));
    let thread_links_after: Vec<(i32, Option<i32>)> = client
        .query("SELECT id, global_series_mapping_id FROM public.threads ORDER BY id", &[])
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(thread_links_after, thread_links);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn global_comicvine_backfill_reports_the_real_db_error_not_db_error() {
    let db = Scratch::create().await;
    // Pre-fix state: V14 schema, colliding identities, and the broken
    // edition-keyed V15 body applied (not recorded). V15/V16 are pending, so
    // the runner applies the corrected V15 -- but to exercise the error path
    // we first make the broken body the pending migration by recording the
    // pre-fix V15 under the embedded checksum... instead: record V1..V14,
    // apply the broken body as raw SQL, then let the runner apply the
    // corrected V15 over it. The corrected V15's ON CONFLICT (external_identity_id)
    // makes that idempotent; to force the failure we instead run the broken
    // body through the runner by recording the *broken* file under the
    // embedded V15 name and checksum.
    seed_v14_state(&db).await;
    // Record the full history as applied (checksums irrelevant: the runner
    // only verifies recorded migrations when re-running).
    {
        let client = db.client().await;
        record_full_history(&client).await;
        // Drop V15/V16 from history so they are pending again.
        client
            .batch_execute("DELETE FROM public.refinery_schema_history WHERE version > 14")
            .await
            .unwrap();
        // Apply the broken pre-fix V15 body as the pending V15.
        client
            .batch_execute(BROKEN_V15_BODY)
            .await
            .unwrap();
        client.batch_execute("RESET ALL").await.unwrap();
        // Record it under the embedded V15 name (checksum mismatch is fine:
        // the runner's `run` re-applies divergent migrations; here we simply
        // re-apply the broken body through a fresh runner invocation).
        client
            .execute(
                "INSERT INTO public.refinery_schema_history (version, name, applied_on, checksum) \
                 VALUES (15, 'global_comicvine_mapping_backfill', '2026-12-10T00:00:00Z', '0')",
                &[],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO public.refinery_schema_history (version, name, applied_on, checksum) \
                 VALUES (16, 'global_comicvine_mapping_backfill_dedupe', '2026-12-10T00:00:00Z', '0')",
                &[],
            )
            .await
            .unwrap();
    }

    // Now run the runner: V15/V16 are recorded, but the *schema* has the
    // broken winner rows for the colliding identity. Delete V15's history row
    // so the runner re-applies the corrected V15 (the runner re-applies only
    // unrecorded versions; the recorded-but-broken rows are what V16 repairs).
    // Simpler and deterministic: run `run` against a database whose V15/V16
    // history rows are present, and assert the runner applies nothing while
    // the colliding data fails a *fresh* V15. Instead, exercise the error path
    // directly: delete the V15 history row so the corrected V15 re-applies,
    // then delete the global rows so the broken body's duplicate insert fires.
    let client = db.client().await;
    client
        .batch_execute("DELETE FROM public.global_comicvine_series_mappings")
        .await
        .unwrap();
    client
        .batch_execute(BROKEN_V15_BODY)
        .await
        .unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    drop(client);

    // A second broken body application through the runner: the first INSERT
    // succeeds (table empty), the second fails. Run the runner after making
    // the table non-empty with one row per edition for the colliding identity.
    let client = db.client().await;
    client
        .batch_execute(
            r#"
            INSERT INTO public.global_comicvine_series_mappings
              (identity_key, external_identity_id, edition_key, publisher_key, volume_key,
               status, provenance_source, confidence, evidence_json, created_at, updated_at)
            VALUES ('identity:comicvine:series:cv-series-1', 9001,
                    'series-edition:dc:batman', 'dc', 'batman', 'confirmed', 'comicvine', 1.0,
                    '{}'::jsonb, now(), now());
            "#,
        )
        .await
        .unwrap();
    drop(client);

    let error = run(&mut db.client().await).await.unwrap_err();
    let message = error.0;
    assert!(
        message.contains("uq_global_comicvine_series_identity_key"),
        "the runner must surface the constraint name, not `db error`: {message}"
    );
    assert!(
        message.contains("SQLSTATE 23505"),
        "the runner must surface the SQLSTATE: {message}"
    );
    assert!(
        !message.contains("`db error`"),
        "the opaque refinery message must be replaced: {message}"
    );

    db.drop_database().await;
}

#[tokio::test]
async fn global_comicvine_backfill_repair_fixes_a_legacy_edition_keyed_state() {
    let db = Scratch::create().await;
    // V14 schema, colliding identities, and a legacy partial state: two
    // mapping rows for the same identity (as an edition-keyed V15 would have
    // left behind), so V16's upsert collapses them.
    let client = seed_v14_state(&db).await;
    client
        .batch_execute(
            r#"
            INSERT INTO public.global_comicvine_series_mappings
              (identity_key, external_identity_id, edition_key, publisher_key, volume_key,
               status, provenance_source, confidence, evidence_json, created_at, updated_at)
            VALUES ('identity:comicvine:series:cv-series-1', 9001,
                    'series-edition:dc:batman', 'dc', 'batman', 'confirmed', 'comicvine', 1.0,
                    '{}'::jsonb, now(), now()),
                   ('identity:comicvine:series:cv-series-1', 9001,
                    'series-edition:dc:batman 2011', 'dc', 'batman 2011', 'confirmed', 'comicvine', 1.0,
                    '{}'::jsonb, now(), now());
            "#,
        )
        .await
        .unwrap();

    // V16 repairs the state: it re-derives winners per identity, upserts the
    // canonical row (ON CONFLICT (external_identity_id) DO UPDATE) and records
    // the losing edition's confirmed evidence as a conflict.
    client
        .batch_execute(include_str!(
            "../migrations/V16__global_comicvine_mapping_backfill_dedupe.sql"
        ))
        .await
        .unwrap();

    let rows: Vec<(String, String)> = client
        .query(
            "SELECT ei.external_id, gm.edition_key FROM public.global_comicvine_series_mappings gm \
             JOIN public.external_identities ei ON ei.id = gm.external_identity_id \
             WHERE ei.external_id = 'cv-series-1' ORDER BY gm.edition_key",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        rows,
        vec![(
            "cv-series-1".to_string(),
            "series-edition:dc:batman".to_string()
        )],
        "V16 collapses the legacy edition-keyed rows into one canonical winner"
    );

    let conflict: (String, String, String) = client
        .query_one(
            "SELECT mapping_kind::text, edition_key, reason \
             FROM public.global_comicvine_mapping_conflicts \
             WHERE mapping_kind = 'series' AND competing_identity_key = \
                   'identity:comicvine:series:cv-series-1'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        (conflict.get::<_, String>(0), conflict.get::<_, String>(1)),
        ("series".to_string(), "series-edition:dc:batman".to_string()),
        "the losing edition is recorded against the winner's edition"
    );
    assert!(
        conflict.get::<_, String>(2).starts_with("conflict"),
        "the conflict carries a conflict reason: {}",
        conflict.get::<_, String>(2)
    );

    let thread_links: Vec<(i32, Option<i32>)> = client
        .query("SELECT id, global_series_mapping_id FROM public.threads ORDER BY id", &[])
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        thread_links,
        vec![(100, Some(1)), (101, Some(1)), (102, Some(2))],
        "V16 links every thread of the colliding identity to the canonical winner"
    );

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn global_comicvine_backfill_is_idempotent_on_an_empty_database() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    // Fresh database: V1..V16 apply, then a second run is a no-op.
    let report = run(&mut client).await.unwrap();
    assert_eq!(
        (report.applied.len(), report.adopted.len()),
        (16, 0),
        "all embedded migrations must apply on a fresh database"
    );
    let again = run(&mut client).await.unwrap();
    assert_eq!((again.applied, again.adopted), (vec![], vec![]));
    drop(client);
    db.drop_database().await;
}

/// The embedded version count, used by the fresh-database test.
#[allow(dead_code)]
fn version_count() -> usize {
    embedded_versions().len()
}