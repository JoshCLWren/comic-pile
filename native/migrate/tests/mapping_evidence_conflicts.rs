#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7643 checks for `U1797957184__mapping_evidence_mapping_conflicts`: the
//! backfill copies conflict evidence into `mapping_evidence` and the five
//! conflict facts into `mapping_conflict_facts`; reads rebuild the JSON; the
//! trigger keeps both in step; the strict backfill stops on an unfit value.
#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/mapping_evidence_conflict_support.rs"]
mod conflict_support;
#[path = "support/migration_files.rs"]
mod migration_files;
use comicvine::Scratch;
use conflict_support::{conflict_evidence_counts, fixtures, insert_conflict, rebuilt, SEED};
use migration_files::all_migrations;
use refinery::Runner;
use serde_json::json;
use tokio_postgres::Client;
const MAPPING_EVIDENCE_CONFLICTS: i32 = 1797957184;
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
    // Pin to the pre-drop schema: this test seeds and reads the legacy
    // evidence_json column to prove the #7643 backfill and trigger. The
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
    // Deleting a referenced row keeps its id: the FK clears, the id moves to
    // repairs as `dangling`, and the read path still returns it.
    client
        .batch_execute(
            "DELETE FROM issue_external_identity_mappings WHERE id = 86432;
             INSERT INTO users (id, username, email, password_hash, created_at)
             VALUES (76431, 'conflict-deleted', 'deleted@example.test', 'x', NOW());",
        )
        .await
        .unwrap();
    insert_conflict(
        &client,
        96472,
        "issue",
        "conflict-edition-72",
        &json!({"user_id": 76431}),
    )
    .await;
    client
        .batch_execute("DELETE FROM users WHERE id = 76431")
        .await
        .unwrap();
    let preserved = client
        .query_one(
            "SELECT f.user_id, f.personal_issue_mapping_id,
                    (SELECT string_agg(r.repair_tag || ':' || r.field || '=' || r.value,
                                       ',' ORDER BY r.field)
                     FROM mapping_evidence_repairs r
                     JOIN mapping_evidence e ON e.id = r.evidence_id
                     WHERE e.mapping_conflict_id = 96470 AND r.repair_tag = 'dangling')
             FROM mapping_conflict_facts f WHERE f.conflict_id = 96470",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(preserved.get::<_, Option<i32>>(0), Some(76430));
    assert_eq!(preserved.get::<_, Option<i32>>(1), None);
    assert_eq!(
        preserved.get::<_, Option<String>>(2).as_deref(),
        Some("dangling:personal_mapping_id=86432")
    );
    assert_eq!(
        rebuilt(&client, 96470).await,
        json!({
            "user_id": 76430, "personal_mapping_id": 86432, "status": "candidate",
            "external_id": "5000-3", "edition_key": "e21", "source": "owner"
        }),
        "the deleted mapping id still reads back from repairs"
    );
    let deleted_user: Option<i32> = client
        .query_one(
            "SELECT user_id FROM mapping_conflict_facts WHERE conflict_id = 96472",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(deleted_user, None);
    assert_eq!(
        rebuilt(&client, 96472).await,
        json!({"user_id": 76431}),
        "the deleted user id still reads back from repairs"
    );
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
        .batch_execute(
            "DELETE FROM global_comicvine_mapping_conflicts WHERE id IN (96470, 96471, 96472)",
        )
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
    // Named so the wait below is observed on this exact backend.
    b.batch_execute("SET application_name = 'mapping_conflict_writer_b'")
        .await
        .unwrap();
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
        let updated = b
            .execute(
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
        (b, updated)
    });

    // B must be waiting on A's row lock before A commits, as PostgreSQL
    // reports it: no fixed delay, and a B that never started fails here.
    let mut waiting = 0;
    for attempt in 0..10_000 {
        waiting = a
            .query_one(
                "SELECT count(*) FROM pg_stat_activity
                 WHERE application_name = 'mapping_conflict_writer_b'
                   AND wait_event_type = 'Lock'",
                &[],
            )
            .await
            .unwrap()
            .get::<_, i64>(0);
        if waiting == 1 {
            break;
        }
        assert!(
            attempt < 9_999,
            "the second writer never waited on the first"
        );
        tokio::task::yield_now().await;
    }
    assert_eq!(waiting, 1, "the second writer waited on the first");
    a.batch_execute("COMMIT").await.unwrap();
    let (b, updated) = b_task.await.unwrap();
    assert_eq!(updated, 1);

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
