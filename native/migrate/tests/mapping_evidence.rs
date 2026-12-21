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
/// per mapping, written before the migration runs. External identity ids
/// start at 976411 because earlier migrations seed that table.
const SEED: &str = r#"
    INSERT INTO users (id, username, email, password_hash, created_at)
    VALUES (76411, 'evidence-reader', 'evidence@example.test', 'x', NOW());
    INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, total_issues)
    VALUES (76411, 76411, 'Evidence Thread', 'Comic', 12, 1, 'active', 12),
           (76412, 76411, 'Second Evidence Thread', 'Comic', 1, 2, 'active', 1);
    INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
    SELECT 76410 + n, 76411, n::text, 'unread', n, NOW() FROM generate_series(1, 13) AS n;
    INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    SELECT 976410 + n, 'comicvine', 'issue', '4000-' || (976410 + n), '{}'::json, NOW(), NOW()
    FROM generate_series(1, 13) AS n;
"#;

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
        "read_via_reprint": true, "source_list_id": 31,
        "reason": "declared order", "restores_declared_run": true
    });
    let notes = json!({
        "source": "repair",
        "repair": "moved after #6517 review",
        "precedence_6517": {"winner": "series", "loser_id": 77, "nested": {"a": [1, 2]}},
        "repair_6517_20261217": {"before": null, "after": "4000-1"}
    });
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
    let all = all_migrations();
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

    let error = migrate_all(&mut client)
        .await
        .expect_err("the strict backfill must stop");
    let message = format!("{error:?}");
    assert!(
        message.contains("unknown_key=1") && message.contains("volume_id=1"),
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
