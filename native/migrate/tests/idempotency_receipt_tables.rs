#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed rehearsal for the #7648 additive receipt normalization
//! (`U1797813566__idempotency_receipt_tables`): the typed tables reproduce
//! exactly what both `response_json` columns held (including list order and the
//! nullable issue/thread ids), a replay copies nothing twice, malformed JSON
//! aborts the migration before anything is copied, and the real FKs cascade.
//! The malformed-JSON refusal cases live in `idempotency_receipt_refusals.rs`.
//!
//! Fixtures cover every key and type variant in the issue inventory plus the
//! odd ones: SQL NULL and JSON null payloads, a whole custom_cbl_lists object,
//! a legacy plan_id/source object and a scalar-only object, empty arrays,
//! absent optional catalog keys, duplicate and out-of-order positions, integer
//! JSON values and null issue/thread ids.
//!
//! Each test creates and drops its own scratch database on the local
//! disposable server named by `MIGRATE_TEST_DATABASE_URL`.

use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_migrations.rs"]
mod receipt_migrations;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_migrations::{real_migrations, refinery_migrations, run_migrations, target_version};
use receipt_scratch::Scratch;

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
              (764835, 764830, 'Fixture/Receipt5.cbl', 'Receipt 5', 1, 'hash-5', 'rev-receipts', TRUE, NOW(), NOW()),
              (764836, 764830, 'Fixture/Receipt6.cbl', 'Receipt 6', 1, 'hash-6', 'rev-receipts', TRUE, NOW(), NOW()),
              (764837, 764830, 'Fixture/Receipt7.cbl', 'Receipt 7', 1, 'hash-7', 'rev-receipts', TRUE, NOW(), NOW());
            INSERT INTO public.custom_cbl_lists
              (id, user_id, name, description, mode, created_at, updated_at)
            VALUES (764840, 764800, 'Receipt List', NULL, 'loose', NOW(), NOW());
            "#,
        )
        .await
        .unwrap();
}

/// Catalog receipts: one with every key (three covers, two refused rows, null
/// issue/thread ids, saved/unchanged/unresolved statuses), one old receipt
/// with only the keys that predate refused_rows/cover_outcomes, one with empty
/// arrays, and a JSON null payload (the column is NOT NULL, so SQL NULL cannot
/// occur).
async fn seed_catalog_receipts(client: &Client) {
    let full = format!(
        r#"{{"idempotency_key": "key-full",
             "confirmed_issue_ids": [764810, 764811],
             "already_confirmed_issue_ids": [764811],
             "needs_review_issue_ids": [764810],
             "hydration_queued_issue_ids": [764811],
             {SERIES_MAPPING},
             "refused_rows": [
               {{"row_id": "row-refused", "issue_id": 764810,
                 "thread_id": 764801, "reason_code": "row_not_applicable",
                 "correlation_id": "corr-1"}},
               {{"row_id": "row-refused-no-ids", "issue_id": null,
                 "thread_id": null, "reason_code": "row_not_applicable",
                 "correlation_id": "corr-2"}}
             ],
             "cover_outcomes": [
               {{"row_id": "row-a", "issue_id": 764810, "thread_id": 764801,
                 "status": "saved"}},
               {{"row_id": "row-b", "issue_id": 764811, "thread_id": null,
                 "status": "unresolved", "reason_code": "provider_has_no_artwork"}},
               {{"row_id": "row-c", "issue_id": null, "thread_id": 764801,
                 "status": "unchanged"}}
             ]}}"#,
        SERIES_MAPPING = SERIES_MAPPING
    );
    let old = format!(
        r#"{{"idempotency_key": "key-old",
             "confirmed_issue_ids": [764810],
             {SERIES_MAPPING}}}"#,
        SERIES_MAPPING = SERIES_MAPPING
    );
    let empty = format!(
        r#"{{"idempotency_key": "key-empty",
             "confirmed_issue_ids": [], "already_confirmed_issue_ids": [],
             "needs_review_issue_ids": [], "hydration_queued_issue_ids": [],
             {SERIES_MAPPING}, "refused_rows": [], "cover_outcomes": []}}"#,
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
                'fp-old', $2::text::json, NOW(), NOW()),
               (764852, 764800, 'key-empty', 'catalog_series_mapping_commit',
                'fp-empty', $3::text::json, NOW(), NOW()),
               (764854, 764800, 'key-json-null', 'catalog_series_mapping_commit',
                'fp-json-null', 'null'::json, NOW(), NOW())",
            &[&full, &old, &empty],
        )
        .await
        .unwrap();
}

/// CBL receipts: full payload (unsorted and duplicated position lists, overlap
/// decisions, selections), SQL NULL and JSON null payloads, a whole
/// custom_cbl_lists object, a legacy plan_id/source object, a scalar-only
/// object, and empty lists.
async fn seed_cbl_receipts(client: &Client) {
    let full = r#"{"custom_cbl_list_id": 764840, "list_version": 3,
        "name": "Receipt List",
        "reused_positions": [5, 2, 5],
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
    let scalar_only = r#"{"custom_cbl_list_id": 764840, "list_version": 1,
        "name": "Receipt List"}"#;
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
               (764864, 764800, 764835, 764840, 'fp-cbl-empty', NOW(), $4::text::jsonb),
               (764865, 764800, 764836, 764840, 'fp-cbl-json-null', NOW(), 'null'::jsonb),
               (764866, 764800, 764837, 764840, 'fp-cbl-scalar', NOW(), $5::text::jsonb)",
            &[&full, &whole_list, &legacy_plan, &empty, &scalar_only],
        )
        .await
        .unwrap();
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
    let mut migrations = real_migrations();
    let version = target_version(&migrations);
    // Only migrations through the one under test (#7648): #7661's drop
    // removes the JSON columns this round-trip compares against.
    migrations.retain(|(candidate, _, _)| *candidate <= version);
    let prior = refinery_migrations(&migrations, Some(version));
    let all = refinery_migrations(&migrations, None);

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    seed_base(&client).await;
    seed_catalog_receipts(&client).await;
    seed_cbl_receipts(&client).await;
    run_migrations(&mut client, &all).await;

    // Catalog: three series mappings (full, old, empty); full receipt has 5
    // issue rows, 3 covers and 2 refused rows; the old receipt has 1 issue row.
    // CBL: 7 position rows (3 reused including the duplicate + 3 created + 1
    // excluded) and 2 overlap decisions; SQL NULL, JSON null, whole-list, plan,
    // scalar-only and empty payloads copy zero rows.
    assert_eq!(count(&client, "catalog_commit_receipt_series").await, 3);
    assert_eq!(count(&client, "catalog_commit_receipt_issues").await, 6);
    assert_eq!(count(&client, "catalog_commit_receipt_covers").await, 3);
    assert_eq!(
        count(&client, "catalog_commit_receipt_refused_rows").await,
        2
    );
    assert_eq!(count(&client, "cbl_adoption_receipt_positions").await, 7);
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
    assert_eq!(count(&client, "cbl_adoption_receipt_positions").await, 7);

    // The FKs are real: deleting an issue removes every receipt row that
    // references it, and deleting a receipt removes its remaining children.
    client
        .execute("DELETE FROM public.issues WHERE id = 764811", &[])
        .await
        .unwrap();
    assert_eq!(count(&client, "catalog_commit_receipt_issues").await, 3);
    assert_eq!(count(&client, "catalog_commit_receipt_covers").await, 2);
    assert_eq!(
        count(&client, "catalog_commit_receipt_refused_rows").await,
        2
    );
    client
        .execute(
            "DELETE FROM public.catalog_commit_receipts WHERE id = 764850",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(count(&client, "catalog_commit_receipt_series").await, 2);
    assert_eq!(count(&client, "catalog_commit_receipt_issues").await, 1);
    assert_eq!(count(&client, "catalog_commit_receipt_covers").await, 0);
    assert_eq!(
        count(&client, "catalog_commit_receipt_refused_rows").await,
        0
    );
    // The CBL receipt children belong to a different receipt and stay.
    assert_eq!(count(&client, "cbl_adoption_receipt_positions").await, 7);

    drop(client);
    db.drop_database().await;
}
