#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7641 DB-backed checks for `U1797822109__mapping_evidence`: the backfill
//! copies every evidence key and type variant from
//! `issue_external_identity_mappings.evidence_json` into `mapping_evidence`,
//! the read path rebuilds what the JSON held, the trigger keeps the typed
//! rows in step with later writes, and the strict backfill stops on a value
//! that does not fit.

#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/migration_files.rs"]
mod migration_files;

use comicvine::Scratch;
use migration_files::all_migrations;
use refinery::Runner;
use serde_json::{json, Value};
use tokio_postgres::Client;

const MAPPING_EVIDENCE: i32 = 1797822109;

/// A reader, two threads, one issue per mapping and one external identity
/// per mapping, written before the migration runs. The series is long enough
/// for the measured-shape test (36 + 24 + 116 mappings). External identity ids
/// start at 976411 because earlier migrations seed that table.
const SEED: &str = r#"
    INSERT INTO users (id, username, email, password_hash, created_at)
    VALUES (76411, 'evidence-reader', 'evidence@example.test', 'x', NOW());
    INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, total_issues)
    VALUES (76411, 76411, 'Evidence Thread', 'Comic', 12, 1, 'active', 12),
           (76412, 76411, 'Second Evidence Thread', 'Comic', 1, 2, 'active', 1);
    INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
    SELECT 76410 + n, 76411, n::text, 'unread', n, NOW() FROM generate_series(1, 200) AS n;
    INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    SELECT 976410 + n, 'comicvine', 'issue', '4000-' || (976410 + n), '{}'::json, NOW(), NOW()
    FROM generate_series(1, 200) AS n;
"#;

/// The 21 unknown key/type pairs the production preflight counted, with the
/// counted row count: `verified` string 23, `approved_by_user` boolean 23,
/// `number` string 18, `source_url` string 11, `user_confirmed_read_date`
/// string 6, `work` string 3, `corrected_at` string 3, `verified_from`
/// string 3, `verified_external_issue_url` string 3, `note` string 3,
/// `edition` string 3, `external_issue_id` string 3, `verified_on` string 3,
/// `url` string 2, `owner_repair` string 2, `checked_at` string 2,
/// `local_issue_label` string 1, `date` string 1, `prior_status_6517`
/// string 1, `provider_issue_number` string 1, `provider_volume_id` number 1.
fn unknown_key_fixtures() -> Vec<(&'static str, Value, i32)> {
    vec![
        ("verified", json!("owner"), 23),
        ("approved_by_user", json!(true), 23),
        ("number", json!("7"), 18),
        ("source_url", json!("https://example.test/source"), 11),
        ("user_confirmed_read_date", json!("2026-01-02"), 6),
        ("work", json!("Batman"), 3),
        ("corrected_at", json!("2026-12-01T00:00:00Z"), 3),
        ("verified_from", json!("comicvine"), 3),
        (
            "verified_external_issue_url",
            json!("https://example.test/issue"),
            3,
        ),
        ("note", json!("checked by owner"), 3),
        ("edition", json!("deluxe"), 3),
        ("external_issue_id", json!("4050-1"), 3),
        ("verified_on", json!("2026-12-02"), 3),
        ("url", json!("https://example.test/url"), 2),
        ("owner_repair", json!("yes"), 2),
        ("checked_at", json!("2026-12-03T00:00:00Z"), 2),
        ("local_issue_label", json!("m1"), 1),
        ("date", json!("2026-12-04"), 1),
        ("prior_status_6517", json!("read"), 1),
        ("provider_issue_number", json!("12"), 1),
        ("provider_volume_id", json!(4050), 1),
    ]
}

fn unknown_keys_document() -> Value {
    let mut document = serde_json::Map::new();
    for (key, value, _) in unknown_key_fixtures() {
        document.insert(key.to_string(), value);
    }
    Value::Object(document)
}

/// Each fixture row: its evidence JSON as stored, and what the read path
/// must rebuild. The two differ only where a typed column normalizes the
/// value (a digit string id becomes a number, `method` becomes
/// `match_method`, a numeric issue number becomes text).
fn fixtures() -> Vec<(Value, Value)> {
    let full = json!({
        "thread_id": 76411, "source": "comicvine", "volume_id": 4050,
        "issue_label": "#1", "match_method": "volume_issue_number",
        "rich_metadata_ingested": true, "source_path": "lists/a.cbl",
        "source_position": 3, "comicvine_volume_id": 4050,
        "comicvine_issue_id": 97601, "repository": "DieselTech/CBL",
        "position": 7, "revision_sha": "abc123", "content_hash": "f00d"
    });
    let scored = json!({
        "title_score": 0.875, "thread_title": "Evidence Thread",
        "year_compatible": false, "verification": "owner_reviewed",
        "prior_pointer": 12345
    });
    let source_row = json!({
        "source_release_date": "2020-05-01", "source_row": 12,
        "source_title": "Evidence #1", "locg_logical_id": "locg-9",
        "series_external_id": "4050-7", "issue_number": "1",
        "read_via_reprint": "Absolute Reprint Collection", "source_list_id": 31,
        "reason": "declared order", "restores_declared_run": 76411
    });
    let notes = json!({
        "source": "repair",
        "repair": "moved after #6517 review",
        "precedence_6517": {"winner": "series", "loser_id": 77, "nested": {"a": [1, 2]}},
        "repair_6517_20261217": {"before": null, "after": "4000-1"}
    });
    let unknown = unknown_keys_document();
    vec![
        (full.clone(), full),
        (scored.clone(), scored),
        (source_row.clone(), source_row),
        (notes.clone(), notes),
        (
            json!({"volume_id": "4050", "comicvine_issue_id": "97602"}),
            json!({"volume_id": 4050, "comicvine_issue_id": 97602}),
        ),
        (
            json!({"method": "title_year"}),
            json!({"match_method": "title_year"}),
        ),
        (
            json!({"method": "title_year", "match_method": "title_year"}),
            json!({"match_method": "title_year"}),
        ),
        (
            json!({"method": "legacy", "match_method": "volume_issue_number"}),
            json!({"method": "legacy", "match_method": "volume_issue_number"}),
        ),
        (
            json!({"prior_pointer": null, "thread_id": null}),
            json!({"prior_pointer": null, "thread_id": null}),
        ),
        (json!({"issue_number": 1}), json!({"issue_number": "1"})),
        (json!({"thread_id": 999999}), json!({"thread_id": 999999})),
        (json!({}), json!({})),
        (
            json!({"thread_id": 76412, "title_score": "0.5"}),
            json!({"thread_id": 76412, "title_score": 0.5}),
        ),
        (unknown.clone(), unknown),
    ]
}

async fn migrate_before(client: &mut Client) {
    let before: Vec<refinery::Migration> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() < MAPPING_EVIDENCE)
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
    // Pin to the pre-drop schema: this test seeds and reads the legacy
    // evidence_json column to prove the #7641 backfill and trigger. The
    // #7658 drop is covered by mapping_evidence_drop.rs.
    let all: Vec<_> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() < 1798344370)
        .collect();
    let mut runner = Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let result = runner.run_async(client).await.map(|_| ());
    client.batch_execute("RESET ALL").await.unwrap();
    result
}

async fn insert_mapping(client: &Client, index: i32, evidence: &Value) {
    client
        .execute(
            "INSERT INTO issue_external_identity_mappings
                 (id, issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
             VALUES ($1, $1, $1 + 900000, 'confirmed', $2::text::json, NOW(), NOW())",
            &[&(76410 + index), &evidence.to_string()],
        )
        .await
        .unwrap();
}

async fn rebuilt(client: &Client, mapping_id: i32) -> Value {
    let text: String = client
        .query_one(
            "SELECT mapping_evidence_as_json(e.id)::text FROM mapping_evidence e
             WHERE e.issue_identity_mapping_id = $1",
            &[&mapping_id],
        )
        .await
        .unwrap()
        .get(0);
    serde_json::from_str(&text).unwrap()
}

#[tokio::test]
async fn backfill_copies_every_key_and_the_read_path_rebuilds_it() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    let rows = fixtures();
    for (index, (stored, _)) in rows.iter().enumerate() {
        insert_mapping(&client, index as i32 + 1, stored).await;
    }

    migrate_all(&mut client).await.unwrap();

    let copied: i64 = client
        .query_one(
            "SELECT count(*) FROM mapping_evidence WHERE issue_identity_mapping_id IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, rows.len() as i64, "one evidence row per mapping");
    for (index, (stored, expected)) in rows.iter().enumerate() {
        assert_eq!(
            rebuilt(&client, 76410 + index as i32 + 1).await,
            *expected,
            "fixture {index} stored as {stored}"
        );
    }

    let typed = client
        .query_one(
            "SELECT volume_id, comicvine_issue_id, thread_id, source_release_date::text,
                    title_score::text, match_method
             FROM mapping_evidence WHERE issue_identity_mapping_id = $1",
            &[&76415_i32],
        )
        .await
        .unwrap();
    assert_eq!(typed.get::<_, Option<i64>>(0), Some(4050));
    assert_eq!(typed.get::<_, Option<i64>>(1), Some(97602));
    let dangling = client
        .query_one(
            "SELECT e.thread_id, r.value FROM mapping_evidence e
             JOIN mapping_evidence_repairs r ON r.evidence_id = e.id AND r.repair_tag = 'dangling'
             WHERE e.issue_identity_mapping_id = $1",
            &[&76421_i32],
        )
        .await
        .unwrap();
    assert_eq!(
        dangling.get::<_, Option<i32>>(0),
        None,
        "no FK to a missing thread"
    );
    assert_eq!(dangling.get::<_, String>(1), "999999");
    let unparsed: i64 = client
        .query_one(
            "SELECT count(*) FROM mapping_evidence_repairs WHERE repair_tag = 'unparsed'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(unparsed, 0);
    db.drop_database().await;
}

/// The measured production shapes: RECEIPT-63 counted 28,213 source rows,
/// 28,080 copyable and 133 RAISE on the first head (36 rows with a TEXT
/// `read_via_reprint`, 24 with an INTEGER `restores_declared_run`, and 21
/// unknown key/type pairs). Every category is seeded at its production count;
/// the 133 production rows overlapped keys, so the fixture proves each
/// category's count rather than one invented overlap.
#[tokio::test]
async fn production_unfit_shapes_copy_and_a_rerun_is_idempotent() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();

    let mut rows: Vec<Value> = Vec::new();
    rows.extend((0..36).map(|_| json!({"read_via_reprint": "Absolute Reprint Collection"})));
    rows.extend((0..24).map(|_| json!({"restores_declared_run": 76411})));
    for (key, value, count) in unknown_key_fixtures() {
        for _ in 0..count {
            let mut document = serde_json::Map::new();
            document.insert(key.to_string(), value.clone());
            rows.push(Value::Object(document));
        }
    }
    for (index, evidence) in rows.iter().enumerate() {
        insert_mapping(&client, index as i32 + 1, evidence).await;
    }

    migrate_all(&mut client).await.unwrap();

    let copied: i64 = client
        .query_one(
            "SELECT count(*) FROM mapping_evidence WHERE issue_identity_mapping_id IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, rows.len() as i64, "one evidence row per mapping");
    let unparsed: i64 = client
        .query_one(
            "SELECT count(*) FROM mapping_evidence_repairs WHERE repair_tag = 'unparsed'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        unparsed, 0,
        "every measured production shape fits a typed column"
    );
    for (index, evidence) in rows.iter().enumerate() {
        assert_eq!(
            rebuilt(&client, 76410 + index as i32 + 1).await,
            *evidence,
            "production shape {index}"
        );
    }

    // A second copy pass keeps one evidence row per mapping and no duplicates.
    client
        .query(
            "SELECT public.mapping_evidence_sync_issue_mapping(m.id, m.evidence_json::jsonb)
             FROM public.issue_external_identity_mappings m",
            &[],
        )
        .await
        .unwrap();
    let evidence_after: i64 = client
        .query_one("SELECT count(*) FROM mapping_evidence", &[])
        .await
        .unwrap()
        .get(0);
    let repairs_after: i64 = client
        .query_one("SELECT count(*) FROM mapping_evidence_repairs", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        evidence_after,
        rows.len() as i64,
        "rerun adds no evidence row"
    );
    assert_eq!(repairs_after, 0, "rerun adds no repair row");
    db.drop_database().await;
}

#[tokio::test]
async fn the_trigger_keeps_typed_rows_in_step_and_never_blocks_a_write() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    migrate_all(&mut client).await.unwrap();

    insert_mapping(&client, 1, &json!({"volume_id": 1, "source": "a"})).await;
    assert_eq!(
        rebuilt(&client, 76411).await,
        json!({"volume_id": 1, "source": "a"})
    );

    client
        .execute(
            "UPDATE issue_external_identity_mappings
             SET evidence_json = '{\"volume_id\": \"2\", \"repair\": \"fixed\"}'::json
             WHERE id = 76411",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rebuilt(&client, 76411).await,
        json!({"volume_id": 2, "repair": "fixed"}),
        "an update replaces the typed row and its notes"
    );

    // A status-only update does not touch the evidence copy.
    client
        .execute(
            "UPDATE issue_external_identity_mappings SET status = 'candidate' WHERE id = 76411",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(rebuilt(&client, 76411).await["volume_id"], json!(2));

    // At run time a value that does not fit is kept, and the write succeeds.
    insert_mapping(
        &client,
        2,
        &json!({"volume_id": "not-a-number", "brand_new_key": {"x": 1}}),
    )
    .await;
    assert_eq!(
        rebuilt(&client, 76412).await,
        json!({"volume_id": "not-a-number", "brand_new_key": {"x": 1}})
    );
    let unparsed: Vec<String> = client
        .query(
            "SELECT r.field FROM mapping_evidence_repairs r
             JOIN mapping_evidence e ON e.id = r.evidence_id
             WHERE e.issue_identity_mapping_id = 76412 AND r.repair_tag = 'unparsed'
             ORDER BY r.field",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(unparsed, ["brand_new_key", "volume_id"]);

    // The evidence goes away with its mapping.
    client
        .execute(
            "DELETE FROM issue_external_identity_mappings WHERE id IN (76411, 76412)",
            &[],
        )
        .await
        .unwrap();
    let left: i64 = client
        .query_one(
            "SELECT (SELECT count(*) FROM mapping_evidence) + (SELECT count(*) FROM mapping_evidence_repairs)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(left, 0);

    // Exactly one source per evidence row.
    insert_mapping(&client, 3, &json!({})).await;
    let both = client
        .batch_execute(
            "INSERT INTO mapping_evidence (issue_identity_mapping_id, global_issue_mapping_id)
             VALUES (76413, 1)",
        )
        .await
        .expect_err("two sources must fail");
    let none = client
        .batch_execute("INSERT INTO mapping_evidence (source) VALUES ('x')")
        .await
        .expect_err("no source must fail");
    for error in [both, none] {
        assert_eq!(
            error.as_db_error().and_then(|db| db.constraint()),
            Some("ck_mapping_evidence_one_source"),
            "unexpected error: {error}"
        );
    }
    db.drop_database().await;
}

#[tokio::test]
async fn the_backfill_stops_with_a_report_when_a_value_does_not_fit() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    insert_mapping(&client, 1, &json!({"volume_id": "abc", "source": "ok"})).await;
    insert_mapping(&client, 2, &json!({"unknown_key": 1})).await;
    // A non-scalar in a text column and a non-numeric run id still refuse.
    insert_mapping(&client, 3, &json!({"read_via_reprint": {"nested": true}})).await;
    insert_mapping(&client, 4, &json!({"restores_declared_run": "not-a-run"})).await;

    let error = migrate_all(&mut client)
        .await
        .expect_err("the strict backfill must stop");
    let message = format!("{error:?}");
    assert!(
        message.contains("unknown_key=1")
            && message.contains("volume_id=1")
            && message.contains("read_via_reprint=1")
            && message.contains("restores_declared_run=1"),
        "the report names each key: {message}"
    );
    let table: Option<String> = client
        .query_one("SELECT to_regclass('public.mapping_evidence')::text", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(table, None, "nothing from the failed migration stays");
    db.drop_database().await;
}
