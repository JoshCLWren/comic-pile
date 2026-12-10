#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "support/comicvine.rs"]
mod support;

#[tokio::test]
async fn annual_and_fractional_issue_moves_keep_history_and_unread_progress() {
    let db = support::Scratch::create().await;
    let client = db.client().await;
    comicpile_migrate::run(&mut db.client().await)
        .await
        .unwrap();
    client
        .batch_execute(include_str!("fixtures/annual_membership.sql"))
        .await
        .unwrap();
    for migration in [
        include_str!("../migrations/V16__global_comicvine_mapping_backfill_dedupe.sql"),
        include_str!("../migrations/V18__exact_comicvine_provider_relationships.sql"),
    ] {
        client.batch_execute(migration).await.unwrap();
    }
    for _ in 0..2 {
        client
            .batch_execute(include_str!(
                "../migrations/V20__reviewed_publishing_series_membership.sql"
            ))
            .await
            .unwrap();
        let row = client.query_one(
            "SELECT i.id, i.thread_id, i.issue_number, t.next_unread_issue_id, t.issues_remaining,
             t.total_issues, e.thread_id, e.rating, e.timestamp='2022-02-02T12:00:00Z'::timestamptz,
             i.status, sibling.status FROM issues i JOIN threads t ON t.id=i.thread_id
             JOIN events e ON e.issue_id=i.id JOIN issues sibling ON sibling.id=t.next_unread_issue_id
             WHERE e.id=77", &[]
        ).await.unwrap();
        assert_eq!(row.get::<_, i32>(0), 22873);
        assert_eq!(row.get::<_, i32>(1), 1021194);
        assert_eq!(row.get::<_, String>(2), "1");
        assert_eq!(row.get::<_, i32>(3), 1138007);
        assert_eq!(row.get::<_, i32>(4), 1);
        assert_eq!(row.get::<_, i32>(5), 2);
        assert_eq!(row.get::<_, i32>(6), 1021194);
        assert_eq!(row.get::<_, f64>(7), 4.5);
        assert!(row.get::<_, bool>(8));
        assert_eq!(row.get::<_, String>(9), "read");
        assert_eq!(row.get::<_, String>(10), "unread");
        let titles: Vec<_> = client.query("SELECT t.title FROM issues i JOIN threads t ON i.thread_id=t.id WHERE i.id=100546 AND i.issue_number='½' AND t.id<>16899",&[]).await.unwrap();
        assert_eq!(titles.len(), 1);
        assert_eq!(titles[0].get::<_, String>(0), "Wizard Presents: The Maxx");
    }
    drop(client);
    db.drop_database().await;
}
