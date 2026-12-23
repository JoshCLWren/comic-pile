#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7642 DB-backed checks for
//! `U1797833079__mapping_evidence_global_issue_mappings`: the backfill copies
//! `global_comicvine_issue_mappings.evidence_json` into `mapping_evidence`
//! (with `proof` and `mapping_evidence_confirmations`), the read path rebuilds
//! what the JSON held, the trigger keeps the typed rows in step with later
//! writes, and the strict backfill stops on a value that does not fit.

#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/migration_files.rs"]
mod migration_files;

use comicvine::Scratch;
use migration_files::all_migrations;
use refinery::Runner;
use serde_json::{json, Value};
use tokio_postgres::Client;

const MAPPING_EVIDENCE_GLOBAL: i32 = 1797833079;

/// A reader, one thread, four issues, enough external identities for every
/// global mapping, and ten personal issue mappings that a confirmation may
/// name. Written before the #7642 migration runs (after #7641's).
const SEED: &str = r#"
    INSERT INTO users (id, username, email, password_hash, created_at)
    VALUES (76420, 'global-evidence-reader', 'global-evidence@example.test', 'x', NOW());
    INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, total_issues)
    VALUES (76420, 76420, 'Global Evidence Thread', 'Comic', 4, 1, 'active', 4);
    INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
    SELECT 76420 + n, 76420, n::text, 'unread', n, NOW() FROM generate_series(1, 4) AS n;
    INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    SELECT 976420 + n, 'comicvine', 'issue', '5000-' || (976420 + n), '{}'::json, NOW(), NOW()
    FROM generate_series(1, 40) AS n;
    INSERT INTO issue_external_identity_mappings
        (id, issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
    SELECT 86420 + n, 76420 + ((n - 1) % 4) + 1, 976420 + n, 'confirmed', '{}'::json, NOW(), NOW()
    FROM generate_series(1, 10) AS n;
"#;

/// Every measured key family for this source: the shared evidence keys, the
/// two #7642 keys (`proof`, `confirmed_issue_mapping_ids`), the one-off repair
/// notes, JSON nulls, the mixed id types, and an empty document.
fn fixtures() -> Vec<(Value, Value)> {
    let full = json!({
        "thread_id": 76420, "source": "comicvine", "volume_id": 4050,
        "issue_label": "#1", "match_method": "volume_issue_number",
        "rich_metadata_ingested": true, "source_path": "lists/a.cbl",
        "source_position": 3, "comicvine_volume_id": 4050,
        "comicvine_issue_id": 97601, "repository": "DieselTech/CBL",
        "position": 7, "revision_sha": "abc123", "content_hash": "f00d"
    });
    let scored = json!({
        "title_score": 0.875, "thread_title": "Global Evidence Thread",
        "year_compatible": false, "verification": "owner_reviewed",
        "prior_pointer": 12345
    });
    let source_row = json!({
        "source_release_date": "2020-05-01", "source_row": 12,
        "source_title": "Evidence #1", "locg_logical_id": "locg-9",
        "series_external_id": "4050-7", "issue_number": "1",
        "read_via_reprint": "Absolute Reprint Collection", "source_list_id": 31,
        "reason": "declared order", "restores_declared_run": 76420
    });
    let notes = json!({
        "source": "repair",
        "repair": "moved after #6517 review",
        "repair_6517_20261217": {"before": null, "after": "4000-1"}
    });
    let confirmed = json!({
        "proof": "comicvine:4050-97601 confirmed by owner",
        "confirmed_issue_mapping_ids": [86423, 86421, 86423],
        "number": "7"
    });
    vec![
        (full.clone(), full),
        (scored.clone(), scored),
        (source_row.clone(), source_row),
        (notes.clone(), notes),
        (confirmed.clone(), confirmed),
        (
            json!({"confirmed_issue_mapping_ids": ["86422"]}),
            json!({"confirmed_issue_mapping_ids": [86422]}),
        ),
        (
            json!({"confirmed_issue_mapping_ids": [86421, 999999]}),
            json!({"confirmed_issue_mapping_ids": [86421, 999999]}),
        ),
        (
            json!({"volume_id": "4050", "comicvine_issue_id": "97602"}),
            json!({"volume_id": 4050, "comicvine_issue_id": 97602}),
        ),
        (
            json!({"method": "title_year"}),
            json!({"match_method": "title_year"}),
        ),
        (
            json!({"method": "legacy", "match_method": "volume_issue_number"}),
            json!({"method": "legacy", "match_method": "volume_issue_number"}),
        ),
        (
            json!({"prior_pointer": null, "thread_id": null, "proof": null,
                   "confirmed_issue_mapping_ids": null}),
            json!({"prior_pointer": null, "thread_id": null, "proof": null,
                   "confirmed_issue_mapping_ids": null}),
        ),
        (json!({"issue_number": 1}), json!({"issue_number": "1"})),
        (json!({"thread_id": 999999}), json!({"thread_id": 999999})),
        (json!({}), json!({})),
        (
            json!({"thread_id": 76420, "title_score": "0.5"}),
            json!({"thread_id": 76420, "title_score": 0.5}),
        ),
        (
            json!({"provider_volume_id": 4050}),
            json!({"provider_volume_id": 4050}),
        ),
    ]
}

async fn migrate_before(client: &mut Client) {
    let before: Vec<refinery::Migration> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() < MAPPING_EVIDENCE_GLOBAL)
        .collect();
    let mut runner = Runner::new(&before);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
}

/// Runs the pending migrations the way production does: the baseline leaves
/// `search_path` empty for the rest of the run, so every name in the
/// migration must carry its schema.
async fn migrate_all(client: &mut Client) -> Result<(), refinery::Error> {
    client.batch_execute("SET search_path = ''").await.unwrap();
    let all = all_migrations();
    let mut runner = Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let result = runner.run_async(client).await.map(|_| ());
    client.batch_execute("RESET ALL").await.unwrap();
    result
}

async fn insert_global(client: &Client, index: i32, evidence: &Value) {
    let mapping_id = 96420 + index;
    let identity_id = 976420 + index;
    client
        .execute(
            "INSERT INTO global_comicvine_issue_mappings
                 (id, identity_key, external_identity_id, edition_key, publisher_key,
                  volume_key, issue_number_key, status, provenance_source, evidence_json,
                  created_at, updated_at)
             VALUES ($1, 'identity:comicvine:issue:5000-' || ($2::int)::text, $2,
                     'issue-edition:comicvine:5000-' || ($2::int)::text, '', '5000', ($3::int)::text,
                     'confirmed', 'test', $4::text::jsonb, NOW(), NOW())",
            &[&mapping_id, &identity_id, &index, &evidence.to_string()],
        )
        .await
        .unwrap();
}

async fn rebuilt(client: &Client, mapping_id: i32) -> Value {
    let text: String = client
        .query_one(
            "SELECT mapping_evidence_as_json(e.id)::text FROM mapping_evidence e
             WHERE e.global_issue_mapping_id = $1",
            &[&mapping_id],
        )
        .await
        .unwrap()
        .get(0);
    serde_json::from_str(&text).unwrap()
}

async fn global_counts(client: &Client) -> (i64, i64, i64) {
    let row = client
        .query_one(
            "SELECT (SELECT count(*) FROM mapping_evidence WHERE global_issue_mapping_id IS NOT NULL),
                    (SELECT count(*) FROM mapping_evidence_confirmations),
                    (SELECT count(*) FROM mapping_evidence_repairs r
                     JOIN mapping_evidence e ON e.id = r.evidence_id
                     WHERE e.global_issue_mapping_id IS NOT NULL
                       AND r.repair_tag = 'unparsed')",
            &[],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1), row.get(2))
}

#[tokio::test]
async fn backfill_copies_global_evidence_and_the_read_path_rebuilds_it() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    let rows = fixtures();
    for (index, (stored, _)) in rows.iter().enumerate() {
        insert_global(&client, index as i32 + 1, stored).await;
    }

    migrate_all(&mut client).await.unwrap();

    let (copied, confirmations, repairs) = global_counts(&client).await;
    assert_eq!(
        copied,
        rows.len() as i64,
        "one evidence row per global mapping"
    );
    assert_eq!(
        confirmations, 4,
        "3 ordered ids (one duplicate) + 1 string id"
    );
    assert_eq!(repairs, 0, "every measured shape fits");
    for (index, (stored, expected)) in rows.iter().enumerate() {
        assert_eq!(
            rebuilt(&client, 96420 + index as i32 + 1).await,
            *expected,
            "fixture {index} stored as {stored}"
        );
    }

    let proof: String = client
        .query_one(
            "SELECT proof FROM mapping_evidence WHERE global_issue_mapping_id = $1",
            &[&96425_i32],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(proof, "comicvine:4050-97601 confirmed by owner");
    let order: Vec<i32> = client
        .query(
            "SELECT c.issue_identity_mapping_id FROM mapping_evidence_confirmations c
             JOIN mapping_evidence e ON e.id = c.evidence_id
             WHERE e.global_issue_mapping_id = $1 ORDER BY c.ordinal",
            &[&96425_i32],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        order,
        [86423, 86421, 86423],
        "array order and duplicates kept"
    );

    // A second copy pass keeps one evidence row and no extra derived rows.
    client
        .query(
            "SELECT public.mapping_evidence_sync_global_issue_mapping(m.id, m.evidence_json)
             FROM public.global_comicvine_issue_mappings m",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(global_counts(&client).await, (rows.len() as i64, 4, 0));
    db.drop_database().await;
}

/// The production deploy failed on these three legacy provenance keys: they
/// have no typed column, so the writer keeps them in `mapping_evidence_repairs`.
/// The backfill must accept them (they are preserved, not lost) and the read
/// path must return the original JSON unchanged, including values that are not
/// ids at all.
#[tokio::test]
async fn legacy_provenance_keys_are_preserved_and_do_not_stop_the_backfill() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    let stored = [
        json!({
            "volume_id": "4050",
            "confirmed_mapping": 86421,
            "prior_global_mapping_id": 96420,
            "prior_link": 86422
        }),
        json!({
            "confirmed_mapping": "confirmed",
            "prior_global_mapping_id": "96421",
            "prior_link": {"identity": "identity:comicvine:issue:5000-2"}
        }),
    ];
    let expected = [
        json!({
            "volume_id": 4050,
            "confirmed_mapping": 86421,
            "prior_global_mapping_id": 96420,
            "prior_link": 86422
        }),
        stored[1].clone(),
    ];
    for (index, evidence) in stored.iter().enumerate() {
        insert_global(&client, index as i32 + 1, evidence).await;
    }

    migrate_all(&mut client)
        .await
        .expect("legacy provenance keys must not stop the backfill");

    let (copied, confirmations, repairs) = global_counts(&client).await;
    assert_eq!(copied, stored.len() as i64);
    assert_eq!(confirmations, 0);
    assert_eq!(
        repairs,
        3 * stored.len() as i64,
        "each legacy key is kept verbatim as an unparsed repair"
    );
    for (index, evidence) in expected.iter().enumerate() {
        assert_eq!(
            rebuilt(&client, 96420 + index as i32 + 1).await,
            *evidence,
            "read path must reproduce the original JSON exactly"
        );
    }
    db.drop_database().await;
}

#[tokio::test]
async fn the_trigger_keeps_typed_rows_in_step_and_never_blocks_a_write() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    migrate_all(&mut client).await.unwrap();

    insert_global(
        &client,
        1,
        &json!({"proof": "p", "confirmed_issue_mapping_ids": [86421]}),
    )
    .await;
    assert_eq!(
        rebuilt(&client, 96421).await,
        json!({"proof": "p", "confirmed_issue_mapping_ids": [86421]})
    );

    client
        .execute(
            "UPDATE global_comicvine_issue_mappings
             SET evidence_json = '{\"volume_id\": \"2\", \"repair\": \"fixed\",
                                   \"confirmed_issue_mapping_ids\": [86422]}'::jsonb
             WHERE id = 96421",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rebuilt(&client, 96421).await,
        json!({"volume_id": 2, "repair": "fixed", "confirmed_issue_mapping_ids": [86422]}),
        "an update replaces the typed row and its derived rows"
    );

    // A status-only update does not touch the evidence copy.
    client
        .execute(
            "UPDATE global_comicvine_issue_mappings SET status = 'candidate' WHERE id = 96421",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(rebuilt(&client, 96421).await["volume_id"], json!(2));

    // At run time a value that does not fit is kept, and the write succeeds.
    insert_global(
        &client,
        2,
        &json!({"volume_id": "not-a-number", "brand_new_key": {"x": 1},
                "confirmed_issue_mapping_ids": [999999]}),
    )
    .await;
    assert_eq!(
        rebuilt(&client, 96422).await,
        json!({"volume_id": "not-a-number", "brand_new_key": {"x": 1},
               "confirmed_issue_mapping_ids": [999999]})
    );
    let unparsed: Vec<String> = client
        .query(
            "SELECT r.field FROM mapping_evidence_repairs r
             JOIN mapping_evidence e ON e.id = r.evidence_id
             WHERE e.global_issue_mapping_id = 96422 AND r.repair_tag = 'unparsed'
             ORDER BY r.field",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        unparsed,
        ["brand_new_key", "volume_id"],
        "a dangling confirmation id is a repair, not an unparsed value"
    );

    // A non-integer confirmation element is a repair too: the cast guard must
    // keep the user's write from failing with a raw integer cast error.
    client
        .execute(
            "UPDATE global_comicvine_issue_mappings
             SET evidence_json = '{\"confirmed_issue_mapping_ids\": [86421, \"not-an-int\"]}'::jsonb
             WHERE id = 96422",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rebuilt(&client, 96422).await,
        json!({"confirmed_issue_mapping_ids": [86421, "not-an-int"]}),
        "the unfit element is kept in repairs, not cast"
    );

    // The evidence and its derived rows go away with their mapping.
    client
        .execute(
            "DELETE FROM global_comicvine_issue_mappings WHERE id IN (96421, 96422)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(global_counts(&client).await, (0, 0, 0));

    // Exactly one source per evidence row.
    insert_global(&client, 3, &json!({})).await;
    let both = client
        .batch_execute(
            "INSERT INTO mapping_evidence (issue_identity_mapping_id, global_issue_mapping_id)
             VALUES (86421, 96423)",
        )
        .await
        .expect_err("two sources must fail");
    assert_eq!(
        both.as_db_error().and_then(|db| db.constraint()),
        Some("ck_mapping_evidence_one_source")
    );
    db.drop_database().await;
}

#[tokio::test]
async fn the_backfill_stops_with_a_report_when_a_value_does_not_fit() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    insert_global(&client, 1, &json!({"proof": {"nested": true}})).await;
    insert_global(
        &client,
        2,
        &json!({"confirmed_issue_mapping_ids": [86421, "not-an-int"]}),
    )
    .await;
    insert_global(&client, 3, &json!({"unknown_key": 1})).await;
    insert_global(
        &client,
        4,
        &json!({"confirmed_issue_mapping_ids": "not-an-array"}),
    )
    .await;
    insert_global(&client, 5, &json!("not-an-object")).await;

    let error = migrate_all(&mut client)
        .await
        .expect_err("the strict backfill must stop");
    let message = format!("{error:?}");
    assert!(
        message.contains("proof=1")
            && message.contains("confirmed_issue_mapping_ids=2")
            && message.contains("unknown_key=1"),
        "the report names each key: {message}"
    );
    let confirmations: Option<String> = client
        .query_one(
            "SELECT to_regclass('public.mapping_evidence_confirmations')::text",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        confirmations, None,
        "nothing from the failed migration stays"
    );
    let copied: i64 = client
        .query_one(
            "SELECT count(*) FROM mapping_evidence WHERE global_issue_mapping_id IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, 0, "nothing was copied before the RAISE");
    db.drop_database().await;
}
