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
    client
        .batch_execute(
            "DELETE FROM global_comicvine_series_mappings
             WHERE identity_key='identity:comicvine:series:3623'",
        )
        .await
        .unwrap();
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
        let parent: String = client
            .query_one(
                "SELECT s.identity_key FROM issues i
                 JOIN global_comicvine_issue_mappings g ON g.id=i.global_issue_mapping_id
                 JOIN global_comicvine_series_mappings s ON s.id=g.series_mapping_id
                 JOIN threads t ON t.id=i.thread_id AND t.global_series_mapping_id=s.id
                 WHERE i.id=22873",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(parent, "identity:comicvine:series:3623");
        let copies = client
            .query(
                "SELECT i.id,i.thread_id,i.status,e.rating FROM issues i
                 JOIN events e ON e.issue_id=i.id AND e.thread_id=i.thread_id
                 WHERE i.id IN (101797,1999990) ORDER BY i.id",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(copies.len(), 2);
        for (row, (issue, thread, rating)) in copies
            .into_iter()
            .zip([(101797, 180, 4.0), (1999990, 1021198, 5.0)])
        {
            assert_eq!(row.get::<_, i32>(0), issue);
            assert_eq!(row.get::<_, i32>(1), thread);
            assert_eq!(row.get::<_, String>(2), "read");
            assert_eq!(row.get::<_, f64>(3), rating);
        }
        let unread_order: Vec<(i32, i32)> = client
            .query(
                "SELECT c.issue_id,c.position FROM custom_cbl_entries c
                 JOIN issues i ON i.id=c.issue_id
                 WHERE c.list_id=100 AND i.status='unread' ORDER BY c.position",
                &[],
            )
            .await
            .unwrap()
            .into_iter()
            .map(|row| (row.get(0), row.get(1)))
            .collect();
        assert_eq!(unread_order, vec![(1999991, 1), (1138007, 3)]);
        let titles: Vec<_> = client.query("SELECT t.title FROM issues i JOIN threads t ON i.thread_id=t.id WHERE i.id=100546 AND i.issue_number='½' AND t.id<>16899",&[]).await.unwrap();
        assert_eq!(titles.len(), 1);
        assert_eq!(titles[0].get::<_, String>(0), "Wizard Presents: The Maxx");
    }
    drop(client);
    db.drop_database().await;
}
