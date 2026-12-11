#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "support/comicvine.rs"]
mod support;
const REPAIR: &str =
    include_str!("../migrations/V21__reject_whittier_legacy_identity_collision.sql");

#[tokio::test]
async fn rejects_only_legacy_collision_preserving_both_reading_records() {
    let db = support::Scratch::create().await;
    let client = db.client().await;
    for sql in [
        include_str!("../migrations/V1__baseline.sql"),
        "RESET ALL",
        include_str!("../migrations/V14__global_comicvine_identity_mappings.sql"),
        include_str!("../migrations/V15__global_comicvine_mapping_backfill.sql"),
        include_str!("fixtures/whittier_collision.sql"),
        include_str!("../migrations/V18__exact_comicvine_provider_relationships.sql"),
    ] {
        client.batch_execute(sql).await.unwrap();
    }
    let snapshot =
        "SELECT jsonb_agg(to_jsonb(i)-'global_issue_mapping_id' ORDER BY id)::text FROM issues i";
    let history_sql = "SELECT jsonb_build_object('events',(SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM events e),'cbl',(SELECT jsonb_agg(to_jsonb(c) ORDER BY position) FROM custom_cbl_entries c))::text";
    let history: String = client.query_one(history_sql, &[]).await.unwrap().get(0);
    let before: String = client.query_one(snapshot, &[]).await.unwrap().get(0);
    // A changed provider identity must fail closed without rejecting anything.
    client.batch_execute("BEGIN; UPDATE external_identities SET metadata_json='{\"volume_id\":999,\"issue_number\":\"1\"}' WHERE id=22569").await.unwrap();
    let error = client.batch_execute(REPAIR).await.unwrap_err();
    assert!(error
        .as_db_error()
        .unwrap()
        .message()
        .contains("preflight failed"));
    client.batch_execute("ROLLBACK").await.unwrap();
    // Numeric coincidences in another installation are unrelated, not blockers.
    client.batch_execute("BEGIN; UPDATE threads SET title='Unrelated' WHERE id=16752; UPDATE external_identities SET external_id='123' WHERE id=22569").await.unwrap();
    client.batch_execute(REPAIR).await.unwrap();
    let status: String = client
        .query_one(
            "SELECT status FROM issue_external_identity_mappings WHERE issue_id=99851",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(status, "confirmed");
    client.batch_execute("ROLLBACK").await.unwrap();
    // Recognized collection with a moved issue must never silently skip repair.
    client
        .batch_execute(
            "BEGIN; UPDATE issues SET thread_id=18997,issue_number='2',position=2 WHERE id=99851",
        )
        .await
        .unwrap();
    assert!(client
        .batch_execute(REPAIR)
        .await
        .unwrap_err()
        .as_db_error()
        .unwrap()
        .message()
        .contains("preflight failed"));
    client.batch_execute("ROLLBACK").await.unwrap();
    client
        .batch_execute(
            "UPDATE threads SET title='My renamed Legacy' WHERE id=16752;
         UPDATE threads SET title='My renamed Whittier' WHERE id=18997",
        )
        .await
        .unwrap();
    let mut previous = None;
    for _ in 0..2 {
        client
            .batch_execute(&format!("BEGIN; {REPAIR} COMMIT;"))
            .await
            .unwrap();
        let after: String = client.query_one(snapshot, &[]).await.unwrap().get(0);
        assert_eq!(before, after);
        let history_after: String = client.query_one(history_sql, &[]).await.unwrap().get(0);
        assert_eq!(history, history_after);
        let state: String = client.query_one(
            "SELECT jsonb_agg(to_jsonb(m) ORDER BY id)::text FROM issue_external_identity_mappings m", &[]
        ).await.unwrap().get(0);
        if let Some(previous) = previous.replace(state.clone()) {
            assert_eq!(previous, state);
        }
        let row = client.query_one("SELECT (SELECT status FROM issue_external_identity_mappings WHERE issue_id=99851), (SELECT global_issue_mapping_id FROM issues WHERE id=99851), (SELECT status FROM issue_external_identity_mappings WHERE issue_id=117674), (SELECT global_issue_mapping_id FROM issues WHERE id=117674)", &[]).await.unwrap();
        assert_eq!(row.get::<_, String>(0), "rejected");
        assert_eq!(row.get::<_, Option<i32>>(1), None);
        assert_eq!(row.get::<_, String>(2), "confirmed");
        assert_eq!(row.get::<_, Option<i32>>(3), Some(3347));
    }
    drop(client);
    db.drop_database().await;
}
