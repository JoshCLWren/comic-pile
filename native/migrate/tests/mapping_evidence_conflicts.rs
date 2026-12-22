#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7643 checks for `U1797957184__mapping_evidence_mapping_conflicts`: the
//! backfill copies conflict evidence into `mapping_evidence` and the five
//! conflict facts into `mapping_conflict_facts`; reads rebuild the JSON; the
//! trigger keeps both in step; the strict backfill stops on an unfit value.
#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/migration_files.rs"]
mod migration_files;
use comicvine::Scratch;
use migration_files::all_migrations;
use refinery::Runner;
use serde_json::{json, Value};
use tokio_postgres::Client;
const MAPPING_EVIDENCE_CONFLICTS: i32 = 1797957184;
/// A reader, thread, issues, identities, personal mappings and global winners.
const SEED: &str = r#"
    INSERT INTO users (id, username, email, password_hash, created_at)
    VALUES (76430, 'conflict-reader', 'conflict@example.test', 'x', NOW());
    INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, total_issues)
    VALUES (76430, 76430, 'Conflict Thread', 'Comic', 3, 1, 'active', 3);
    INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
    SELECT 76430 + n, 76430, n::text, 'unread', n, NOW() FROM generate_series(1, 3) AS n;
    INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    VALUES (976431, 'comicvine', 'issue', '5000-1', '{}'::json, NOW(), NOW()),
           (976432, 'comicvine', 'issue', '5000-2', '{}'::json, NOW(), NOW()),
           (976433, 'comicvine', 'series', '5000-series-1', '{}'::json, NOW(), NOW()),
           (976434, 'comicvine', 'series', '5000-series-2', '{}'::json, NOW(), NOW());
    INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    SELECT 976440 + n, 'comicvine', 'issue', '5000-pool-' || (976440 + n), '{}'::json, NOW(), NOW()
    FROM generate_series(1, 10) AS n;
    INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    SELECT 976450 + n, 'comicvine', 'series', '5000-series-pool-' || (976450 + n), '{}'::json, NOW(), NOW()
    FROM generate_series(1, 10) AS n;
    INSERT INTO issue_external_identity_mappings
        (id, issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
    SELECT 86430 + n, 76430 + ((n - 1) % 3) + 1, 976440 + n, 'confirmed', '{}'::json, NOW(), NOW()
    FROM generate_series(1, 10) AS n;
    INSERT INTO thread_external_series_mappings
        (id, thread_id, external_identity_id, status, created_at, updated_at)
    SELECT 76460 + n, 76430, 976450 + n, 'confirmed', NOW(), NOW()
    FROM generate_series(1, 10) AS n;
    INSERT INTO global_comicvine_issue_mappings
        (id, identity_key, external_identity_id, edition_key, publisher_key, volume_key,
         issue_number_key, status, provenance_source, evidence_json, created_at, updated_at)
    VALUES (96431, 'identity:comicvine:issue:5000-1', 976431,
            'issue-edition:comicvine:5000-1', '', '5000', '1', 'confirmed', 'test',
            '{}'::jsonb, NOW(), NOW());
    INSERT INTO global_comicvine_series_mappings
        (id, identity_key, external_identity_id, edition_key, publisher_key, volume_key,
         status, provenance_source, confidence, evidence_json, created_at, updated_at)
    VALUES (96432, 'identity:comicvine:series:5000-series-1', 976433,
            'series-edition:comicvine:5000-series-1', '', '5000', 'confirmed', 'test',
            1.0, '{}'::jsonb, NOW(), NOW());
"#;
/// Each fixture row: mapping kind, stored JSON, expected rebuilt JSON.
fn fixtures() -> Vec<(&'static str, Value, Value)> {
    let facts = |edition: &str, personal: Value, external: &str| {
        json!({
            "edition_key": edition,
            "personal_mapping_id": personal,
            "user_id": 76430,
            "external_id": external,
            "status": "confirmed"
        })
    };
    let full = json!({
        "edition_key": "issue-edition:comicvine:4050-1", "personal_mapping_id": 86431,
        "user_id": 76430, "external_id": "5000-2", "status": "confirmed",
        "thread_id": 76430, "source": "comicvine", "volume_id": 4050,
        "issue_label": "#1", "match_method": "volume_issue_number",
        "rich_metadata_ingested": true, "source_path": "lists/a.cbl",
        "source_position": 3, "comicvine_volume_id": 4050,
        "comicvine_issue_id": 97601, "repository": "DieselTech/CBL",
        "position": 7, "revision_sha": "abc123", "content_hash": "f00d"
    });
    let mut normalized_stored = facts("e2", json!("86432"), "5000-2");
    normalized_stored["user_id"] = json!("76430");
    normalized_stored["status"] = json!("candidate");
    normalized_stored["volume_id"] = json!("4050");
    normalized_stored["method"] = json!("title_year");
    let mut normalized_expected = normalized_stored.clone();
    normalized_expected["personal_mapping_id"] = json!(86432);
    normalized_expected["user_id"] = json!(76430);
    normalized_expected["volume_id"] = json!(4050);
    let _ = normalized_expected
        .as_object_mut()
        .unwrap()
        .remove("method");
    normalized_expected["match_method"] = json!("title_year");
    let series = json!({
        "edition_key": "series-edition:comicvine:old",
        "personal_mapping_id": 76461,
        "user_id": 76430,
        "external_id": "5000-series-2",
        "status": "confirmed"
    });
    let nulls = json!({
        "user_id": null,
        "personal_mapping_id": null,
        "status": null,
        "external_id": null,
        "edition_key": null,
        "prior_pointer": null
    });
    let mut notes = facts("e5", json!(86433), "5000-2");
    notes["repair"] = json!("moved after #6517 review");
    notes["repair_6517_20261217"] = json!({"before": null, "after": "4000-1"});
    notes["method"] = json!("legacy");
    notes["match_method"] = json!("volume_issue_number");
    let dangling = json!({
        "thread_id": 999999,
        "user_id": 999999,
        "personal_mapping_id": 999999,
        "status": "confirmed",
        "external_id": "5000-2",
        "edition_key": "e7"
    });
    let mut text_numbers = facts("x", json!(86432), "unused");
    text_numbers["edition_key"] = json!(123);
    text_numbers["external_id"] = json!(50002);
    let mut text_numbers_expected = text_numbers.clone();
    text_numbers_expected["edition_key"] = json!("123");
    text_numbers_expected["external_id"] = json!("50002");
    vec![
        ("issue", full.clone(), full),
        ("issue", normalized_stored, normalized_expected),
        ("series", series.clone(), series),
        ("issue", nulls.clone(), nulls),
        ("issue", notes.clone(), notes),
        ("series", json!({}), json!({})),
        ("issue", dangling.clone(), dangling),
        ("issue", text_numbers, text_numbers_expected),
    ]
}
async fn migrate_before(client: &mut Client) {
    let before: Vec<refinery::Migration> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() < MAPPING_EVIDENCE_CONFLICTS)
        .collect();
    let mut runner = Runner::new(&before);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
}
/// Runs pending migrations the way production does: the baseline leaves
/// `search_path` empty, so every name in the migration must carry its schema.
async fn migrate_all(client: &mut Client) -> Result<(), refinery::Error> {
    client.batch_execute("SET search_path = ''").await.unwrap();
    let all = all_migrations();
    let mut runner = Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let result = runner.run_async(client).await.map(|_| ());
    client.batch_execute("RESET ALL").await.unwrap();
    result
}
async fn insert_conflict(
    client: &Client,
    id: i32,
    kind: &str,
    edition_key: &str,
    evidence: &Value,
) {
    let (series_id, issue_id, competing_id) = if kind == "series" {
        (Some(96432_i32), None, 976434_i32)
    } else {
        (None, Some(96431_i32), 976432_i32)
    };
    let competing_key = format!("identity:comicvine:{kind}:fixture-{id}");
    client
        .execute(
            "INSERT INTO global_comicvine_mapping_conflicts
                 (id, mapping_kind, edition_key, winning_series_mapping_id,
                  winning_issue_mapping_id, competing_identity_key,
                  competing_external_identity_id, reason, evidence_json, resolved_at, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'test', $8::text::jsonb, NULL, NOW())",
            &[
                &id,
                &kind,
                &edition_key,
                &series_id,
                &issue_id,
                &competing_key,
                &competing_id,
                &evidence.to_string(),
            ],
        )
        .await
        .unwrap();
}
async fn rebuilt(client: &Client, conflict_id: i32) -> Value {
    let text: String = client
        .query_one(
            "SELECT public.global_comicvine_mapping_conflict_evidence_json($1)::text",
            &[&conflict_id],
        )
        .await
        .unwrap()
        .get(0);
    serde_json::from_str(&text).unwrap()
}
async fn conflict_evidence_counts(client: &Client) -> (i64, i64) {
    let row = client
        .query_one(
            "SELECT (SELECT count(*) FROM mapping_evidence WHERE mapping_conflict_id IS NOT NULL),
                    (SELECT count(*) FROM mapping_evidence_repairs r
                     JOIN mapping_evidence e ON e.id = r.evidence_id
                     WHERE e.mapping_conflict_id IS NOT NULL
                       AND r.repair_tag = 'unparsed')",
            &[],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1))
}
#[tokio::test]
async fn backfill_copies_conflicts_and_the_read_path_rebuilds_every_fixture() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    let rows = fixtures();
    for (index, (kind, stored, _)) in rows.iter().enumerate() {
        insert_conflict(
            &client,
            96440 + index as i32 + 1,
            kind,
            &format!("conflict-edition-{index}"),
            stored,
        )
        .await;
    }
    migrate_all(&mut client).await.unwrap();
    let (copied, unparsed) = conflict_evidence_counts(&client).await;
    assert_eq!(copied, rows.len() as i64, "one evidence row per conflict");
    assert_eq!(unparsed, 0, "every measured shape fits");
    for (index, (kind, stored, expected)) in rows.iter().enumerate() {
        assert_eq!(
            rebuilt(&client, 96440 + index as i32 + 1).await,
            *expected,
            "{kind} fixture {index} stored as {stored}"
        );
    }
    let typed = client
        .query_one(
            "SELECT user_id, personal_issue_mapping_id, personal_series_mapping_id,
                    competing_status, competing_external_id, competing_edition_key
             FROM mapping_conflict_facts WHERE conflict_id = 96441",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        (
            typed.get::<_, Option<i32>>(0),
            typed.get::<_, Option<i32>>(1),
            typed.get::<_, Option<i32>>(2),
            typed
                .get::<_, Option<String>>(3)
                .as_deref()
                .map(str::to_owned),
            typed.get::<_, Option<String>>(4),
            typed.get::<_, Option<String>>(5),
        ),
        (
            Some(76430),
            Some(86431),
            None,
            Some("confirmed".to_owned()),
            Some("5000-2".to_owned()),
            Some("issue-edition:comicvine:4050-1".to_owned()),
        )
    );
    // V16 repair shape: conflict row key is the winner's, JSON key is the
    // competing mapping's; both survive separately.
    let repair_key = client
        .query_one(
            "SELECT c.edition_key, f.competing_edition_key, f.personal_series_mapping_id
             FROM global_comicvine_mapping_conflicts c
             JOIN mapping_conflict_facts f ON f.conflict_id = c.id
             WHERE c.id = 96443",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        (
            repair_key.get::<_, String>(0),
            repair_key.get::<_, Option<String>>(1),
            repair_key.get::<_, Option<i32>>(2),
        ),
        (
            "conflict-edition-2".to_owned(),
            Some("series-edition:comicvine:old".to_owned()),
            Some(76461),
        )
    );
    // Dangling ids stay in repairs, not in the FK columns.
    let dangling = client
        .query_one(
            "SELECT f.user_id, f.personal_issue_mapping_id,
                    (SELECT string_agg(r.field || ':' || r.repair_tag, ',' ORDER BY r.field)
                     FROM mapping_evidence_repairs r
                     JOIN mapping_evidence e ON e.id = r.evidence_id
                     WHERE e.mapping_conflict_id = 96447)
             FROM mapping_conflict_facts f WHERE f.conflict_id = 96447",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(dangling.get::<_, Option<i32>>(0), None);
    assert_eq!(dangling.get::<_, Option<i32>>(1), None);
    let tags: String = dangling.get(2);
    assert!(tags.contains("user_id:dangling"), "{tags}");
    assert!(tags.contains("personal_mapping_id:dangling"), "{tags}");
    // A second copy pass keeps one evidence row and no extra repairs.
    client
        .query(
            "SELECT public.mapping_evidence_sync_mapping_conflict(c.id, c.evidence_json)
             FROM public.global_comicvine_mapping_conflicts c",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        conflict_evidence_counts(&client).await,
        (rows.len() as i64, 0)
    );
    db.drop_database().await;
}
#[tokio::test]
async fn the_trigger_keeps_typed_rows_in_step_and_never_blocks_a_write() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    migrate_all(&mut client).await.unwrap();
    let doc = json!({
        "user_id": 76430, "personal_mapping_id": 86431, "status": "confirmed",
        "external_id": "5000-2", "edition_key": "e20",
        "volume_id": "4050", "repair": "fixed"
    });
    insert_conflict(&client, 96470, "issue", "conflict-edition-70", &doc).await;
    assert_eq!(
        rebuilt(&client, 96470).await,
        json!({
            "user_id": 76430, "personal_mapping_id": 86431, "status": "confirmed",
            "external_id": "5000-2", "edition_key": "e20",
            "volume_id": 4050, "repair": "fixed"
        })
    );
    client
        .execute(
            "UPDATE global_comicvine_mapping_conflicts
             SET evidence_json = '{\"user_id\": \"76430\", \"personal_mapping_id\": 86432,
                                   \"status\": \"candidate\", \"external_id\": \"5000-3\",
                                   \"edition_key\": \"e21\", \"source\": \"owner\"}'::jsonb
             WHERE id = 96470",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rebuilt(&client, 96470).await,
        json!({
            "user_id": 76430, "personal_mapping_id": 86432, "status": "candidate",
            "external_id": "5000-3", "edition_key": "e21", "source": "owner"
        }),
        "an update replaces the typed row and its conflict facts"
    );
    let status: Option<String> = client
        .query_one(
            "SELECT competing_status FROM mapping_conflict_facts WHERE conflict_id = 96470",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(status.as_deref(), Some("candidate"));
    // A reason-only update does not touch the evidence copy.
    client
        .execute(
            "UPDATE global_comicvine_mapping_conflicts SET reason = 'other' WHERE id = 96470",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(rebuilt(&client, 96470).await["edition_key"], json!("e21"));
    // At run time values that do not fit are kept, and the write succeeds.
    let unfit = json!({
        "user_id": "not-an-int", "personal_mapping_id": 999999, "status": "bogus",
        "external_id": {"nested": true}, "edition_key": "e22", "brand_new_key": 7
    });
    insert_conflict(&client, 96471, "issue", "conflict-edition-71", &unfit).await;
    assert_eq!(
        rebuilt(&client, 96471).await,
        unfit,
        "the unfit conflict facts and unknown key round-trip unchanged"
    );
    let unparsed: Vec<String> = client
        .query(
            "SELECT r.field FROM mapping_evidence_repairs r
             JOIN mapping_evidence e ON e.id = r.evidence_id
             WHERE e.mapping_conflict_id = 96471 AND r.repair_tag = 'unparsed'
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
        ["brand_new_key", "external_id", "status", "user_id"],
        "a dangling personal mapping id is a repair, not an unparsed value"
    );
    // Exactly one source per evidence row.
    let both = client
        .batch_execute(
            "INSERT INTO mapping_evidence (mapping_conflict_id, global_issue_mapping_id)
             VALUES (96470, 96431)",
        )
        .await
        .expect_err("two sources must fail");
    assert_eq!(
        both.as_db_error().and_then(|db| db.constraint()),
        Some("ck_mapping_evidence_one_source")
    );
    // The evidence and its repairs go away with their conflict.
    client
        .batch_execute("DELETE FROM global_comicvine_mapping_conflicts WHERE id IN (96470, 96471)")
        .await
        .unwrap();
    assert_eq!(conflict_evidence_counts(&client).await, (0, 0));
    db.drop_database().await;
}
#[tokio::test]
async fn the_backfill_stops_with_a_report_when_a_value_does_not_fit() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    insert_conflict(
        &client,
        96480,
        "issue",
        "conflict-edition-80",
        &json!({
            "user_id": "not-an-int", "personal_mapping_id": "not-an-int",
            "status": "bogus", "external_id": {"nested": true},
            "edition_key": [1]
        }),
    )
    .await;
    insert_conflict(
        &client,
        96481,
        "issue",
        "conflict-edition-81",
        &json!({"unknown_key": 1}),
    )
    .await;
    let error = migrate_all(&mut client)
        .await
        .expect_err("the strict backfill must stop");
    let message = format!("{error:?}");
    assert!(
        message.contains("status=1")
            && message.contains("user_id=1")
            && message.contains("personal_mapping_id=1")
            && message.contains("external_id=1")
            && message.contains("edition_key=1")
            && message.contains("unknown_key=1"),
        "the report names each key: {message}"
    );
    let table: i64 = client
        .query_one(
            "SELECT count(*) FROM information_schema.tables
             WHERE table_schema = 'public'
               AND table_name = 'mapping_conflict_facts'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(table, 0, "the failed migration transaction rolls back");
    let copied: i64 = client
        .query_one(
            "SELECT count(*) FROM mapping_evidence WHERE mapping_conflict_id IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, 0, "nothing was copied before the RAISE");
    db.drop_database().await;
}

#[tokio::test]
async fn concurrent_writers_leave_typed_rows_matching_the_final_json() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    migrate_all(&mut client).await.unwrap();

    let initial = json!({
        "user_id": 76430, "personal_mapping_id": 86431, "status": "confirmed",
        "external_id": "5000-2", "edition_key": "e0"
    });
    insert_conflict(&client, 96490, "issue", "conflict-edition-90", &initial).await;

    let a = db.client().await;
    let b = db.client().await;
    a.batch_execute("BEGIN").await.unwrap();
    a.execute(
        "UPDATE global_comicvine_mapping_conflicts
         SET evidence_json = $1::text::jsonb WHERE id = 96490",
        &[&json!({
            "user_id": 76430, "personal_mapping_id": 86431, "status": "candidate",
            "external_id": "5000-2", "edition_key": "ea", "source": "a"
        })
        .to_string()],
    )
    .await
    .unwrap();

    let b_task = tokio::spawn(async move {
        b.execute(
            "UPDATE global_comicvine_mapping_conflicts
             SET evidence_json = $1::text::jsonb WHERE id = 96490",
            &[&json!({
                "user_id": 76430, "personal_mapping_id": 86432, "status": "deferred",
                "external_id": "5000-3", "edition_key": "eb", "source": "b"
            })
            .to_string()],
        )
        .await
        .unwrap();
        b
    });

    // Let B block on the row lock held by A.
    std::thread::sleep(std::time::Duration::from_millis(200));
    a.batch_execute("COMMIT").await.unwrap();
    let b = b_task.await.unwrap();

    let expected = json!({
        "user_id": 76430, "personal_mapping_id": 86432, "status": "deferred",
        "external_id": "5000-3", "edition_key": "eb", "source": "b"
    });
    assert_eq!(rebuilt(&client, 96490).await, expected);
    let facts = client
        .query_one(
            "SELECT user_id, personal_issue_mapping_id, competing_status,
                    competing_external_id, competing_edition_key
             FROM mapping_conflict_facts WHERE conflict_id = 96490",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(facts.get::<_, Option<i32>>(0), Some(76430));
    assert_eq!(facts.get::<_, Option<i32>>(1), Some(86432));
    assert_eq!(
        facts.get::<_, Option<String>>(2).as_deref(),
        Some("deferred")
    );
    assert_eq!(facts.get::<_, Option<String>>(3).as_deref(), Some("5000-3"));
    assert_eq!(facts.get::<_, Option<String>>(4).as_deref(), Some("eb"));
    drop(b);
    db.drop_database().await;
}
