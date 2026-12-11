#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "support/comicvine.rs"]
mod support;

const CANONICAL: &str =
    include_str!("../migrations/V18__exact_comicvine_provider_relationships.sql");
const REVIEWED: &str = include_str!("../migrations/V19__reviewed_comicvine_issue_identities.sql");

const READING_STATE: &str = "SELECT jsonb_build_array(
    (SELECT jsonb_agg(to_jsonb(i)-'global_issue_mapping_id' ORDER BY id) FROM issues i),
    (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM events e),
    (SELECT jsonb_agg(to_jsonb(c) ORDER BY id) FROM custom_cbl_entries c))::text";

const CANONICAL_STATE: &str = "SELECT jsonb_build_array(
    (SELECT jsonb_agg(to_jsonb(g) ORDER BY id) FROM global_comicvine_issue_mappings g),
    (SELECT jsonb_agg(to_jsonb(g) ORDER BY id) FROM global_comicvine_series_mappings g),
    (SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM issue_external_identity_mappings m),
    (SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM thread_external_series_mappings m),
    (SELECT jsonb_agg(to_jsonb(t) ORDER BY id) FROM threads t))::text";

async fn snapshot(client: &tokio_postgres::Client, sql: &str) -> String {
    client.query_one(sql, &[]).await.unwrap().get(0)
}

#[tokio::test]
async fn authority_issues_keep_their_personal_ids_and_link_to_three_runs() {
    let db = support::Scratch::create().await;
    let client = db.client().await;
    let sibling_writer = db.client().await;
    for sql in [
        include_str!("../migrations/V1__baseline.sql"),
        "RESET ALL",
        include_str!("../migrations/V2__queue_exclusion_groups.sql"),
        include_str!("../migrations/V14__global_comicvine_identity_mappings.sql"),
        include_str!("fixtures/authority_recovery.sql"),
        include_str!("../migrations/V15__global_comicvine_mapping_backfill.sql"),
        include_str!("../migrations/V16__global_comicvine_mapping_backfill_dedupe.sql"),
    ] {
        client.batch_execute(sql).await.unwrap();
    }
    // Reproduce the observed V16 links, including the wrong original-run parent.
    client.batch_execute("UPDATE issues SET global_issue_mapping_id = (SELECT id FROM global_comicvine_issue_mappings WHERE external_identity_id=201)").await.unwrap();
    client.batch_execute(CANONICAL).await.unwrap();
    let (manifest, _) = REVIEWED.split_once("-- A deployment").unwrap();
    let fixtures = include_str!("fixtures/reviewed_comicvine_manifest.sql");
    client
        .batch_execute(&format!("{manifest}\n{fixtures}"))
        .await
        .unwrap();

    for change in [
        "INSERT INTO threads(id,user_id,title,format,issues_remaining,queue_position,status,total_issues)
         VALUES(1900000,1,'Moved issue fixture','Comic',1,1900000,'active',1);
         UPDATE issues SET thread_id=1900000 WHERE id=1119159",
        "DELETE FROM issues WHERE id=1119159",
    ] {
        client.batch_execute("BEGIN").await.unwrap();
        client.batch_execute(change).await.unwrap();
        let err = client.batch_execute(REVIEWED).await.unwrap_err();
        let error = err.as_db_error().unwrap();
        assert!(error.message().contains("matched 177 of 178 issues"));
        assert!(error.message().contains("1119159"));
        client.batch_execute("ROLLBACK").await.unwrap();
    }

    // A renamed run still binds using the confirmed provider claim; a missing
    // canonical series row or claim must instead roll back the whole repair.
    for change in [
        "UPDATE thread_external_series_mappings SET status='rejected' WHERE thread_id=3532",
        "DELETE FROM global_comicvine_series_mappings
         WHERE identity_key='identity:comicvine:series:7499'",
    ] {
        client.batch_execute("BEGIN").await.unwrap();
        client.batch_execute(change).await.unwrap();
        let err = client.batch_execute(REVIEWED).await.unwrap_err();
        assert!(err
            .as_db_error()
            .unwrap()
            .message()
            .contains("Reviewed ComicVine series binding missing for thread 3532 (volume 7499)"));
        client.batch_execute("ROLLBACK").await.unwrap();
    }
    client.batch_execute(
        "UPDATE threads SET title='The Authority Vol. 1',global_series_mapping_id=NULL WHERE id=3532;
         INSERT INTO events(id,type,thread_id,issue_id,issue_number,rating,user_id,timestamp)
         VALUES (77,'rate',3532,1000,'1',4.5,1,'2022-02-02T12:00:00Z');
         INSERT INTO custom_cbl_lists(id,user_id,name,created_at,updated_at)
         VALUES (100,1,'Recovery order',now(),now());
         INSERT INTO custom_cbl_entries(id,list_id,issue_id,position,created_at)
         VALUES (100,100,1119244,1,now()),(101,100,1000,2,now()),(102,100,1119159,3,now())"
    ).await.unwrap();
    let reading_before = snapshot(&client, READING_STATE).await;
    let mut previous = None;
    for _ in 0..2 {
        client.batch_execute(CANONICAL).await.unwrap();
        client.batch_execute("BEGIN").await.unwrap();
        client.batch_execute(REVIEWED).await.unwrap();
        let matched: i64 = client
            .query_one(
                "SELECT count(*) FROM cv_reviewed r JOIN issues i ON i.id=r.issue_id
                 JOIN global_comicvine_issue_mappings m ON m.id=i.global_issue_mapping_id
                 JOIN global_comicvine_series_mappings p ON p.id=m.series_mapping_id
                 WHERE m.identity_key='identity:comicvine:issue:'||r.target
                 AND p.identity_key='identity:comicvine:series:'||r.volume",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(matched, 178);
        let sibling_can_write: bool = sibling_writer
            .query_one("SELECT pg_try_advisory_xact_lock(699001,1)", &[])
            .await
            .unwrap()
            .get(0);
        assert!(!sibling_can_write, "owner mapping writer must wait for V19");

        client.batch_execute("COMMIT").await.unwrap();
        let rows = client
            .query(
                "SELECT i.id,i.status,g.identity_key,s.identity_key,g.updated_at::text
             FROM issues i JOIN global_comicvine_issue_mappings g ON g.id=i.global_issue_mapping_id
             JOIN global_comicvine_series_mappings s ON s.id=g.series_mapping_id
             WHERE i.id IN (1000,1119159,1119244) ORDER BY i.id",
                &[],
            )
            .await
            .unwrap();
        let actual: Vec<(i32, String, String, String, String)> = rows
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
            .collect();
        assert_eq!(actual.len(), 3);
        for (row, (id, status, issue, volume)) in actual.iter().zip([
            (1000, "read", 53619, 7499),
            (1119159, "unread", 98086, 11205),
            (1119244, "unread", 135224, 22539),
        ]) {
            assert_eq!((row.0, row.1.as_str()), (id, status));
            assert_eq!(row.2, format!("identity:comicvine:issue:{issue}"));
            assert_eq!(row.3, format!("identity:comicvine:series:{volume}"));
        }
        assert_eq!(snapshot(&client, READING_STATE).await, reading_before);
        let runs: i64 = client
            .query_one(
                "SELECT count(*) FROM (VALUES (3532,7499),(1019076,11205),(1019088,22539),
              (89,6625),(16955,4250),(16882,5536)) r(thread_id,volume)
             JOIN threads t ON t.id=r.thread_id
             JOIN global_comicvine_series_mappings g ON g.id=t.global_series_mapping_id
             WHERE g.identity_key='identity:comicvine:series:'||r.volume",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(runs, 6);
        let rejected: i64 = client
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings m
             WHERE m.issue_id=247 AND m.status='rejected'
               AND m.rejection_reason='Owner-reviewed provider correction #6517'",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(rejected, 1);
        let state = snapshot(&client, CANONICAL_STATE).await;
        if let Some(before) = previous.replace(state.clone()) {
            assert!(before == state, "re-applying V19 changed canonical state");
        }
    }
    drop(sibling_writer);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn cached_edition_collisions_keep_exact_claims_and_conflict_evidence() {
    let db = support::Scratch::create().await;
    let client = db.client().await;
    for sql in [
        include_str!("../migrations/V1__baseline.sql"),
        "RESET ALL",
        include_str!("../migrations/V2__queue_exclusion_groups.sql"),
        include_str!("../migrations/V14__global_comicvine_identity_mappings.sql"),
        include_str!("fixtures/authority_recovery.sql"),
        include_str!("../migrations/V15__global_comicvine_mapping_backfill.sql"),
        include_str!("../migrations/V16__global_comicvine_mapping_backfill_dedupe.sql"),
    ] {
        client.batch_execute(sql).await.unwrap();
    }
    client.batch_execute(
        "INSERT INTO global_comicvine_series_mappings
             (identity_key,external_identity_id,edition_key,publisher_key,volume_key)
         VALUES ('identity:comicvine:series:11205',102,'fixture-series-11205','','11205')
         ON CONFLICT (external_identity_id) DO NOTHING;
         INSERT INTO global_comicvine_issue_mappings
             (identity_key,external_identity_id,edition_key,publisher_key,volume_key,issue_number_key)
         VALUES ('identity:comicvine:issue:98086',202,'fixture-issue-98086','','11205','1')
         ON CONFLICT (external_identity_id) DO NOTHING;
         UPDATE global_comicvine_issue_mappings
         SET series_mapping_id=(SELECT id FROM global_comicvine_series_mappings WHERE external_identity_id=102)
         WHERE external_identity_id=201;
         DELETE FROM global_comicvine_mapping_conflicts;
         INSERT INTO global_comicvine_mapping_conflicts(mapping_kind,edition_key,winning_issue_mapping_id,
             competing_identity_key,competing_external_identity_id,reason)
         SELECT 'issue',edition_key,id,'exact-claim-fixture',201,'review required'
         FROM global_comicvine_issue_mappings WHERE external_identity_id=201"
    ).await.unwrap();
    client.batch_execute(CANONICAL).await.unwrap();
    client
        .batch_execute(
            "UPDATE global_comicvine_issue_mappings SET edition_key=(SELECT edition_key
          FROM global_comicvine_issue_mappings WHERE external_identity_id=201)
         WHERE external_identity_id=202",
        )
        .await
        .unwrap();
    let rows = client.query(
        "SELECT winning_external_id,user_1_confirmed_external_ids,retained_user_1_confirmed,conflict_count
         FROM global_comicvine_mapping_reconciliation_v
         WHERE mapping_kind='issue' AND edition_key=(SELECT edition_key
             FROM global_comicvine_issue_mappings WHERE external_identity_id=201)
         ORDER BY winning_external_id",
        &[],
    ).await.unwrap();
    assert_eq!(rows.len(), 2);
    for (row, (id, conflicts)) in rows.iter().zip([("53619", 1), ("98086", 0)]) {
        assert_eq!(row.get::<_, String>(0), id);
        assert_eq!(row.get::<_, Vec<String>>(1), vec![id]);
        assert!(row.get::<_, bool>(2));
        assert_eq!(row.get::<_, i32>(3), conflicts);
    }
    let parent: i32 = client
        .query_one(
            "SELECT s.external_identity_id FROM global_comicvine_issue_mappings i
         JOIN global_comicvine_series_mappings s ON s.id=i.series_mapping_id
         WHERE i.external_identity_id=201",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        parent, 102,
        "a nonempty parent must not be rewritten from cache alone"
    );
    client
        .batch_execute(
            "UPDATE global_comicvine_mapping_conflicts SET winning_issue_mapping_id=NULL
         WHERE competing_identity_key='exact-claim-fixture'",
        )
        .await
        .unwrap();
    let orphan_remains: bool = client
        .query_one(
            "SELECT EXISTS(SELECT FROM global_comicvine_mapping_conflicts
         WHERE competing_identity_key='exact-claim-fixture' AND resolved_at IS NULL)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        orphan_remains,
        "the raw ledger must retain unresolved orphan conflicts"
    );
    let inherited: i64 = client
        .query_one(
            "SELECT sum(conflict_count) FROM global_comicvine_mapping_reconciliation_v
         WHERE winning_external_id IN ('53619','98086')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        inherited, 0,
        "an orphan is not attributed by shared edition label"
    );
    drop(client);
    db.drop_database().await;
}
