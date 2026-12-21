#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed rehearsal for the #7648 additive receipt normalization
//! (`U1797813566__idempotency_receipt_tables`): the typed tables reproduce
//! exactly what both `response_json` columns held (including list order and the
//! nullable issue/thread ids), a replay copies nothing twice, malformed JSON
//! aborts the migration before anything is copied, and the real FKs cascade.
//!
//! Fixtures cover every key and type variant in the issue inventory plus the
//! odd ones: NULL cbl payload, a whole custom_cbl_lists object, a legacy
//! plan_id/source object, empty arrays, absent optional catalog keys, integer
//! JSON values and null issue/thread ids.
//!
//! Each test creates and drops its own scratch database on the local
//! disposable server named by `MIGRATE_TEST_DATABASE_URL`.

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .expect("MIGRATE_TEST_DATABASE_URL is required for migration runner tests");
    local_server::assert_local_server(&url);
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
            "migrate_test_receipts_{}_{}",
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

    async fn drop_database(self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .await
            .unwrap();
    }
}

/// The repository's real migrations, sorted the way the runner applies them,
/// as `(version, filename stem, SQL)`.
fn real_migrations() -> Vec<(i32, String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut migrations: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("read migrations directory {}: {error}", dir.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem
                .split_once("__")
                .unwrap_or_else(|| panic!("invalid migration filename: {}", path.display()));
            let version: i32 = prefix
                .get(1..)
                .unwrap_or_else(|| panic!("invalid migration prefix: {}", path.display()))
                .parse()
                .unwrap_or_else(|_| panic!("invalid migration version: {}", path.display()));
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    migrations.sort_by_key(|(version, _, _)| *version);
    migrations
}

/// Version of the #7648 migration under test.
fn target_version(migrations: &[(i32, String, String)]) -> i32 {
    migrations
        .iter()
        .find(|(_, name, _)| name.ends_with("__idempotency_receipt_tables"))
        .map(|(version, _, _)| *version)
        .expect("the #7648 idempotency receipt migration exists")
}

/// Refinery migrations, optionally excluding one version.
fn refinery_migrations(
    migrations: &[(i32, String, String)],
    exclude: Option<i32>,
) -> Vec<refinery::Migration> {
    migrations
        .iter()
        .filter(|(version, _, _)| Some(*version) != exclude)
        .map(|(_, name, sql)| refinery::Migration::unapplied(name, sql).unwrap())
        .collect()
}

async fn run_migrations(client: &mut Client, migrations: &[refinery::Migration]) {
    let mut runner = refinery::Runner::new(migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
}

async fn count(client: &Client, table: &str) -> i64 {
    client
        .query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
        .await
        .unwrap()
        .get(0)
}

const SERIES_MAPPING: &str = r#"
    "series_mapping": {"provider": "comicvine", "external_id": "4050-7648",
                        "status": "confirmed",
                        "evidence_source": "user_series_confirmation"}"#;

/// One reader, one thread with two issues, one series identity, one CBL source
/// with five source lists, and one canonical Reading List.
async fn seed_base(client: &Client) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username, created_at)
            VALUES (764800, 'receipt-owner', NOW());
            INSERT INTO public.threads
              (id, user_id, title, format, issues_remaining, queue_position, status, created_at)
            VALUES (764801, 764800, 'Receipt Series', 'Comic', 2, 1, 'active', NOW());
            INSERT INTO public.issues
              (id, thread_id, issue_number, status, read_at, created_at, position)
            VALUES
              (764810, 764801, '1', 'unread', NULL, NOW(), 1),
              (764811, 764801, '2', 'unread', NULL, NOW(), 2);
            INSERT INTO public.external_identities
              (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES (764820, 'comicvine', 'series', '4050-7648', '{}'::json, NOW(), NOW());
            INSERT INTO public.cbl_sources
              (id, repository, revision_sha, synced_at, created_at, updated_at)
            VALUES (764830, 'fixture/receipts', 'rev-receipts', NOW(), NOW(), NOW());
            INSERT INTO public.cbl_source_lists
              (id, source_id, source_path, name, declared_issue_count, content_hash,
               revision_sha, active, created_at, updated_at)
            VALUES
              (764831, 764830, 'Fixture/Receipt1.cbl', 'Receipt 1', 1, 'hash-1', 'rev-receipts', TRUE, NOW(), NOW()),
              (764832, 764830, 'Fixture/Receipt2.cbl', 'Receipt 2', 1, 'hash-2', 'rev-receipts', TRUE, NOW(), NOW()),
              (764833, 764830, 'Fixture/Receipt3.cbl', 'Receipt 3', 1, 'hash-3', 'rev-receipts', TRUE, NOW(), NOW()),
              (764834, 764830, 'Fixture/Receipt4.cbl', 'Receipt 4', 1, 'hash-4', 'rev-receipts', TRUE, NOW(), NOW()),
              (764835, 764830, 'Fixture/Receipt5.cbl', 'Receipt 5', 1, 'hash-5', 'rev-receipts', TRUE, NOW(), NOW());
            INSERT INTO public.custom_cbl_lists
              (id, user_id, name, description, mode, created_at, updated_at)
            VALUES (764840, 764800, 'Receipt List', NULL, 'loose', NOW(), NOW());
            "#,
        )
        .await
        .unwrap();
}

/// Catalog receipts: one with every key (two covers, one refused row, null
/// thread id, saved and unresolved statuses), one old receipt with only the
/// keys that predate refused_rows/cover_outcomes.
async fn seed_catalog_receipts(client: &Client) {
    let full = format!(
        r#"{{"idempotency_key": "key-full",
             "confirmed_issue_ids": [764810, 764811],
             "already_confirmed_issue_ids": [764811],
             "needs_review_issue_ids": [764810],
             "hydration_queued_issue_ids": [764811],
             {SERIES_MAPPING},
             "refused_rows": [{{"row_id": "row-refused", "issue_id": 764810,
                                "thread_id": 764801,
                                "reason_code": "row_not_applicable",
                                "correlation_id": "corr-1"}}],
             "cover_outcomes": [
               {{"row_id": "row-a", "issue_id": 764810, "thread_id": 764801,
                 "status": "saved"}},
               {{"row_id": "row-b", "issue_id": 764811, "thread_id": null,
                 "status": "unresolved", "reason_code": "provider_has_no_artwork"}}
             ]}}"#,
        SERIES_MAPPING = SERIES_MAPPING
    );
    let old = format!(
        r#"{{"idempotency_key": "key-old",
             "confirmed_issue_ids": [764810],
             {SERIES_MAPPING}}}"#,
        SERIES_MAPPING = SERIES_MAPPING
    );
    client
        .execute(
            "INSERT INTO public.catalog_commit_receipts
               (id, user_id, idempotency_key, endpoint, request_fingerprint,
                response_json, created_at, updated_at)
             VALUES
               (764850, 764800, 'key-full', 'catalog_series_mapping_commit',
                'fp-full', $1::text::json, NOW(), NOW()),
               (764851, 764800, 'key-old', 'catalog_series_mapping_commit',
                'fp-old', $2::text::json, NOW(), NOW())",
            &[&full, &old],
        )
        .await
        .unwrap();
}

/// CBL receipts: full payload (unsorted position lists, overlap decisions,
/// selections), NULL payload, a whole custom_cbl_lists object, a legacy
/// plan_id/source object, and empty lists.
async fn seed_cbl_receipts(client: &Client) {
    let full = r#"{"custom_cbl_list_id": 764840, "list_version": 3,
        "name": "Receipt List",
        "reused_positions": [5, 2],
        "created_positions": [9, 1, 7],
        "excluded_positions": [4],
        "unresolved_positions": [],
        "selections": {"entry_decisions": {"1": "include"},
                       "created_artifacts": {"issue_ids": [764810],
                                             "thread_ids": [764801]}},
        "overlap_decisions": [{"overlap_id": "ov-2", "choice": "second"},
                              {"overlap_id": "ov-1", "choice": "first"}]}"#;
    let whole_list = r#"{"id": 764840, "user_id": 764800, "nodes": [],
        "lanes": [], "ordering_mode": "loose", "created_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-02T00:00:00Z",
        "retired_source_list_ids": [764831]}"#;
    let legacy_plan = r#"{"plan_id": 764840, "source": "fixture"}"#;
    let empty = r#"{"custom_cbl_list_id": 764840, "list_version": 1,
        "name": "Receipt List", "reused_positions": [], "created_positions": [],
        "excluded_positions": [], "unresolved_positions": [],
        "selections": null, "overlap_decisions": []}"#;
    client
        .execute(
            "INSERT INTO public.cbl_adoption_receipts
               (id, user_id, cbl_source_list_id, custom_cbl_list_id,
                request_fingerprint, created_at, response_json)
             VALUES
               (764860, 764800, 764831, 764840, 'fp-cbl-full', NOW(), $1::text::jsonb),
               (764861, 764800, 764832, NULL, 'fp-cbl-null', NOW(), NULL),
               (764862, 764800, 764833, NULL, 'fp-cbl-list', NOW(), $2::text::jsonb),
               (764863, 764800, 764834, NULL, 'fp-cbl-plan', NOW(), $3::text::jsonb),
               (764864, 764800, 764835, 764840, 'fp-cbl-empty', NOW(), $4::text::jsonb)",
            &[&full, &whole_list, &legacy_plan, &empty],
        )
        .await
        .unwrap();
}

/// Malformed seeds run before the target migration; each must refuse it.
async fn seed_malformed_base(client: &Client) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username, created_at)
            VALUES (764800, 'receipt-owner', NOW());
            INSERT INTO public.cbl_sources
              (id, repository, revision_sha, synced_at, created_at, updated_at)
            VALUES (764830, 'fixture/receipts', 'rev-receipts', NOW(), NOW(), NOW());
            INSERT INTO public.cbl_source_lists
              (id, source_id, source_path, name, declared_issue_count, content_hash,
               revision_sha, active, created_at, updated_at)
            VALUES (764831, 764830, 'Fixture/Bad.cbl', 'Bad', 1, 'hash', 'rev', TRUE, NOW(), NOW());
            "#,
        )
        .await
        .unwrap();
}

/// One malformed payload per scratch database: the migration raises with its
/// own message and the transaction rolls back, so no partial copy exists.
async fn assert_malformed_raises(label: &str, seed_sql: &str, payload: &str) {
    let migrations = real_migrations();
    let version = target_version(&migrations);
    let prior = refinery_migrations(&migrations, Some(version));
    let all = refinery_migrations(&migrations, None);

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    seed_malformed_base(&client).await;
    client.execute(seed_sql, &[&payload]).await.unwrap();

    let mut runner = refinery::Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let error = runner.run_async(&mut client).await.unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("idempotency receipt normalization refused"),
        "{label}: expected the #7648 refusal, got {message}"
    );

    for table in [
        "catalog_commit_receipt_series",
        "catalog_commit_receipt_issues",
        "cbl_adoption_receipt_positions",
        "cbl_adoption_receipt_overlap_decisions",
    ] {
        let exists: bool = client
            .query_one(
                &format!("SELECT to_regclass('public.{table}') IS NOT NULL"),
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert!(
            !exists,
            "{label}: the failed migration must not leave {table} behind"
        );
    }

    drop(client);
    db.drop_database().await;
}

async fn assert_round_trip(client: &Client) {
    // Catalog issue lists: every JSON element has the typed row at its index.
    let issue_mismatches: i64 = client
        .query_one(
            r#"
            SELECT count(*)
            FROM public.catalog_commit_receipts AS r
            CROSS JOIN LATERAL (VALUES
                ('confirmed', r.response_json -> 'confirmed_issue_ids'),
                ('already_confirmed', r.response_json -> 'already_confirmed_issue_ids'),
                ('needs_review', r.response_json -> 'needs_review_issue_ids'),
                ('hydration_queued', r.response_json -> 'hydration_queued_issue_ids')
            ) AS lists(outcome, payload)
            CROSS JOIN LATERAL json_array_elements(coalesce(lists.payload, '[]'::json))
                 WITH ORDINALITY AS element(value, ordinality)
            LEFT JOIN public.catalog_commit_receipt_issues AS i
              ON i.receipt_id = r.id
             AND i.outcome = lists.outcome
             AND i.position = (element.ordinality - 1)::integer
            WHERE i.receipt_id IS NULL
               OR i.issue_id IS DISTINCT FROM (element.value #>> '{}')::integer
            "#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(issue_mismatches, 0, "catalog issue rows must round-trip");

    // Series mapping keeps the FK target and both stored strings.
    let series_mismatches: i64 = client
        .query_one(
            r#"
            SELECT count(*)
            FROM public.catalog_commit_receipts AS r
            JOIN public.catalog_commit_receipt_series AS s ON s.receipt_id = r.id
            JOIN public.external_identities AS e ON e.id = s.external_identity_id
            WHERE json_typeof(r.response_json -> 'series_mapping') = 'object'
              AND (
                  e.provider IS DISTINCT FROM r.response_json -> 'series_mapping' ->> 'provider'
               OR e.external_id IS DISTINCT FROM r.response_json -> 'series_mapping' ->> 'external_id'
               OR s.status IS DISTINCT FROM r.response_json -> 'series_mapping' ->> 'status'
               OR s.evidence_source IS DISTINCT FROM r.response_json -> 'series_mapping' ->> 'evidence_source'
              )
            "#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(series_mismatches, 0, "series mapping must round-trip");

    // Cover outcomes, including a null thread id and an absent reason code.
    let cover_mismatches: i64 = client
        .query_one(
            r#"
            SELECT count(*)
            FROM public.catalog_commit_receipts AS r
            CROSS JOIN LATERAL json_array_elements(r.response_json -> 'cover_outcomes')
                 WITH ORDINALITY AS element(value, ordinality)
            LEFT JOIN public.catalog_commit_receipt_covers AS c
              ON c.receipt_id = r.id AND c.position = (element.ordinality - 1)::integer
            WHERE c.receipt_id IS NULL
               OR c.row_id IS DISTINCT FROM element.value ->> 'row_id'
               OR c.issue_id IS DISTINCT FROM (element.value ->> 'issue_id')::integer
               OR c.thread_id IS DISTINCT FROM (element.value ->> 'thread_id')::integer
               OR c.status IS DISTINCT FROM element.value ->> 'status'
               OR c.reason_code IS DISTINCT FROM element.value ->> 'reason_code'
            "#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(cover_mismatches, 0, "cover outcomes must round-trip");

    // Refused rows.
    let refused_mismatches: i64 = client
        .query_one(
            r#"
            SELECT count(*)
            FROM public.catalog_commit_receipts AS r
            CROSS JOIN LATERAL json_array_elements(r.response_json -> 'refused_rows')
                 WITH ORDINALITY AS element(value, ordinality)
            LEFT JOIN public.catalog_commit_receipt_refused_rows AS f
              ON f.receipt_id = r.id AND f.position = (element.ordinality - 1)::integer
            WHERE f.receipt_id IS NULL
               OR f.row_id IS DISTINCT FROM element.value ->> 'row_id'
               OR f.issue_id IS DISTINCT FROM (element.value ->> 'issue_id')::integer
               OR f.thread_id IS DISTINCT FROM (element.value ->> 'thread_id')::integer
               OR f.reason_code IS DISTINCT FROM element.value ->> 'reason_code'
               OR f.correlation_id IS DISTINCT FROM element.value ->> 'correlation_id'
            "#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(refused_mismatches, 0, "refused rows must round-trip");

    // CBL position lists keep their JSON order and duplicates.
    let position_mismatches: i64 = client
        .query_one(
            r#"
            SELECT count(*)
            FROM public.cbl_adoption_receipts AS r
            CROSS JOIN LATERAL (VALUES
                ('created', r.response_json -> 'created_positions'),
                ('reused', r.response_json -> 'reused_positions'),
                ('unresolved', r.response_json -> 'unresolved_positions'),
                ('excluded', r.response_json -> 'excluded_positions')
            ) AS lists(outcome, payload)
            CROSS JOIN LATERAL jsonb_array_elements(coalesce(lists.payload, '[]'::jsonb))
                 WITH ORDINALITY AS element(value, ordinality)
            LEFT JOIN public.cbl_adoption_receipt_positions AS p
              ON p.receipt_id = r.id
             AND p.outcome = lists.outcome
             AND p.ordinal = (element.ordinality - 1)::integer
            WHERE p.receipt_id IS NULL
               OR p.position IS DISTINCT FROM (element.value #>> '{}')::integer
            "#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(position_mismatches, 0, "CBL positions must round-trip");

    // CBL overlap decisions keep their JSON order.
    let overlap_mismatches: i64 = client
        .query_one(
            r#"
            SELECT count(*)
            FROM public.cbl_adoption_receipts AS r
            CROSS JOIN LATERAL jsonb_array_elements(r.response_json -> 'overlap_decisions')
                 WITH ORDINALITY AS element(value, ordinality)
            LEFT JOIN public.cbl_adoption_receipt_overlap_decisions AS d
              ON d.receipt_id = r.id AND d.ordinal = (element.ordinality - 1)::integer
            WHERE d.receipt_id IS NULL
               OR d.overlap_id IS DISTINCT FROM element.value ->> 'overlap_id'
               OR d.choice IS DISTINCT FROM element.value ->> 'choice'
            "#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(overlap_mismatches, 0, "overlap decisions must round-trip");
}

#[tokio::test]
async fn receipt_tables_backfill_round_trip_replay_and_cascade() {
    let migrations = real_migrations();
    let version = target_version(&migrations);
    let prior = refinery_migrations(&migrations, Some(version));
    let all = refinery_migrations(&migrations, None);

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    seed_base(&client).await;
    seed_catalog_receipts(&client).await;
    seed_cbl_receipts(&client).await;
    run_migrations(&mut client, &all).await;

    // Catalog: two series mappings; full receipt has 5 issue rows, 2 covers and
    // 1 refused row; the old receipt has 1 issue row. CBL: 6 position rows
    // (2 reused + 3 created + 1 excluded) and 2 overlap decisions; NULL,
    // whole-list, plan and empty payloads copy zero rows.
    assert_eq!(count(&client, "catalog_commit_receipt_series").await, 2);
    assert_eq!(count(&client, "catalog_commit_receipt_issues").await, 6);
    assert_eq!(count(&client, "catalog_commit_receipt_covers").await, 2);
    assert_eq!(
        count(&client, "catalog_commit_receipt_refused_rows").await,
        1
    );
    assert_eq!(count(&client, "cbl_adoption_receipt_positions").await, 6);
    assert_eq!(
        count(&client, "cbl_adoption_receipt_overlap_decisions").await,
        2
    );

    assert_round_trip(&client).await;

    // R4 plan shape: with sequential scans disabled, the FK lookups and the
    // per-receipt reads use their indexes instead of a table scan.
    client
        .batch_execute("SET enable_seqscan = off")
        .await
        .unwrap();
    for (label, sql, index) in [
        (
            "receipt issues",
            "SELECT issue_id FROM public.catalog_commit_receipt_issues \
             WHERE receipt_id = 764850 AND outcome = 'confirmed' ORDER BY position",
            "catalog_commit_receipt_issues_pkey",
        ),
        (
            "receipt covers by issue",
            "SELECT row_id FROM public.catalog_commit_receipt_covers \
             WHERE issue_id = 764810",
            "ix_catalog_commit_receipt_covers_issue_id",
        ),
        (
            "cbl positions",
            "SELECT position FROM public.cbl_adoption_receipt_positions \
             WHERE receipt_id = 764860 AND outcome = 'created' ORDER BY ordinal",
            "cbl_adoption_receipt_positions_pkey",
        ),
    ] {
        let plan: String = client
            .query(&format!("EXPLAIN {sql}"), &[])
            .await
            .unwrap()
            .iter()
            .map(|row| row.get::<_, String>(0))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            plan.contains(index) && !plan.contains("Seq Scan"),
            "{label}: expected an index path, got {plan}"
        );
    }
    client.batch_execute("RESET enable_seqscan").await.unwrap();

    // Idempotent re-run: forget the version so the same SQL executes again.
    // CREATE ... IF NOT EXISTS and ON CONFLICT DO NOTHING make it a no-op copy.
    client
        .execute(
            "DELETE FROM public.refinery_schema_history WHERE version = $1",
            &[&version],
        )
        .await
        .unwrap();
    run_migrations(&mut client, &all).await;
    assert_eq!(count(&client, "catalog_commit_receipt_issues").await, 6);
    assert_eq!(count(&client, "cbl_adoption_receipt_positions").await, 6);

    // The FKs are real: deleting an issue removes every receipt row that
    // references it, and deleting a receipt removes its remaining children.
    client
        .execute("DELETE FROM public.issues WHERE id = 764811", &[])
        .await
        .unwrap();
    assert_eq!(count(&client, "catalog_commit_receipt_issues").await, 3);
    assert_eq!(count(&client, "catalog_commit_receipt_covers").await, 1);
    client
        .execute(
            "DELETE FROM public.catalog_commit_receipts WHERE id = 764850",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(count(&client, "catalog_commit_receipt_series").await, 1);
    assert_eq!(count(&client, "catalog_commit_receipt_issues").await, 1);
    assert_eq!(count(&client, "catalog_commit_receipt_covers").await, 0);
    assert_eq!(
        count(&client, "catalog_commit_receipt_refused_rows").await,
        0
    );
    // The CBL receipt children belong to a different receipt and stay.
    assert_eq!(count(&client, "cbl_adoption_receipt_positions").await, 6);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn catalog_issue_id_outside_the_pinned_shape_aborts_the_migration() {
    assert_malformed_raises(
        "bad issue id",
        "INSERT INTO public.catalog_commit_receipts
           (id, user_id, idempotency_key, endpoint, request_fingerprint,
            response_json, created_at, updated_at)
         VALUES (764850, 764800, 'bad', 'catalog_series_mapping_commit', 'fp',
                 $1::text::json, NOW(), NOW())",
        r#"{"confirmed_issue_ids": ["not-an-id"]}"#,
    )
    .await;
}

#[tokio::test]
async fn catalog_series_mapping_without_identity_aborts_the_migration() {
    assert_malformed_raises(
        "orphan series",
        "INSERT INTO public.catalog_commit_receipts
           (id, user_id, idempotency_key, endpoint, request_fingerprint,
            response_json, created_at, updated_at)
         VALUES (764850, 764800, 'bad', 'catalog_series_mapping_commit', 'fp',
                 $1::text::json, NOW(), NOW())",
        r#"{"series_mapping": {"provider": "comicvine",
             "external_id": "missing-series", "status": "confirmed",
             "evidence_source": "user_series_confirmation"}}"#,
    )
    .await;
}

#[tokio::test]
async fn cbl_overlap_decision_outside_the_pinned_shape_aborts_the_migration() {
    assert_malformed_raises(
        "bad overlap",
        "INSERT INTO public.cbl_adoption_receipts
           (id, user_id, cbl_source_list_id, request_fingerprint, created_at,
            response_json)
         VALUES (764860, 764800, 764831, 'fp', NOW(), $1::text::jsonb)",
        r#"{"overlap_decisions": [{"overlap_id": "ov-1"}]}"#,
    )
    .await;
}
