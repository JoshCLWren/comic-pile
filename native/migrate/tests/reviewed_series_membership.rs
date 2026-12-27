#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "support/migration_files.rs"]
mod migration_files;
#[path = "support/comicvine.rs"]
mod support;

use migration_files::all_migrations;
use refinery::Runner;

#[tokio::test]
async fn annual_and_fractional_issue_moves_keep_history_and_unread_progress() {
    // Replaying V16/V18/V20 reads and writes the legacy evidence_json column,
    // so pin this historical fixture to the schema just before the #7658 drop.
    let db = support::Scratch::create().await;
    let mut client = db.client().await;
    let before_drop: Vec<_> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() < 1798344370)
        .collect();
    let mut runner = Runner::new(&before_drop);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    // A fresh full migration may seed the shared CBL catalog, including rows
    // for these real ComicVine identities. Remove seeded copies so the fixture
    // owns them (`cbl_source_entries` FKs SET NULL); fixture ids are 8000xxx.
    client
        .batch_execute(
            "DELETE FROM public.external_identities \
             WHERE provider = 'comicvine' AND \
             ((entity_type = 'series' AND external_id IN ('3623', '5765')) \
              OR (entity_type = 'issue' AND external_id IN ('26258', '170912', '78395')))",
        )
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
    // Scope this small production-shaped fixture to its three reviewed records.
    // Execute the actual migration, including its outcome checker, for all three.
    let migration = include_str!("../migrations/V20__reviewed_publishing_series_membership.sql")
        .replacen(
            "-- Build reviewed source evidence",
            "DELETE FROM cv_move_manifest WHERE issue_id NOT IN (22873, 100546, 101797);
             UPDATE cv_move_manifest SET retain_duplicate=true WHERE issue_id=101797;
             -- Build reviewed source evidence",
            1,
        );
    for (drift, issue_id) in [
        (
            "UPDATE thread_external_series_mappings SET status='rejected' WHERE thread_id=1021194",
            22873,
        ),
        ("UPDATE issues SET status='unread' WHERE id=22873", 22873),
        (
            "INSERT INTO issues(id,thread_id,issue_number,status,position,created_at)
             VALUES(1999999,1021194,'1','unread',3,now())",
            22873,
        ),
        (
            "UPDATE issue_external_identity_mappings SET status='rejected' WHERE issue_id=1999990",
            101797,
        ),
        ("UPDATE issues SET status='unread',read_at=NULL WHERE id=1999990", 101797),
        ("UPDATE threads SET global_series_mapping_id=NULL WHERE id=1021198", 101797),
        (
            "UPDATE threads SET global_series_mapping_id=(SELECT id FROM global_comicvine_series_mappings
             WHERE identity_key='identity:comicvine:series:5765') WHERE id=1021194",
            22873,
        ),
        (
            "INSERT INTO global_comicvine_series_mappings(identity_key,external_identity_id,edition_key,publisher_key,volume_key)
             SELECT 'identity:comicvine:series:3623',id,'test-parent','', '3623'
             FROM external_identities WHERE provider='comicvine' AND entity_type='series' AND external_id='3623';
             UPDATE threads SET global_series_mapping_id=(SELECT id FROM global_comicvine_series_mappings
             WHERE identity_key='identity:comicvine:series:3623') WHERE id=1021198",
            101797,
        ),
    ] {
        client.batch_execute("BEGIN").await.unwrap();
        client.batch_execute(drift).await.unwrap();
        let error = client.batch_execute(&migration).await.unwrap_err();
        let message = error.as_db_error().unwrap().message();
        assert!(
            message.contains(&format!(
                "matched 2 of 3 issues; first unmatched issue {issue_id}"
            )),
            "{message}",
        );
        client.batch_execute("ROLLBACK").await.unwrap();
        let source: i32 = client
            .query_one("SELECT thread_id FROM issues WHERE id=22873", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(source, 185, "no moves may survive the failed preflight");
    }

    client
        .batch_execute(
            "INSERT INTO issues(id,thread_id,issue_number,status,position,read_at,created_at)
             VALUES(1999998,1021194,'3','read',2,now(),now());
             UPDATE threads SET next_unread_issue_id=1999998 WHERE id=1021194;
             UPDATE threads SET status='active',next_unread_issue_id=22873 WHERE id=185",
        )
        .await
        .unwrap();
    for expected in [("move", 2), ("already_moved", 2)] {
        client.batch_execute("BEGIN").await.unwrap();
        client.batch_execute(&migration).await.unwrap();
        let outcome_counts: Vec<(String, i64)> = client
            .query(
                "SELECT outcome,count(*) FROM cv_move_disposition GROUP BY outcome ORDER BY outcome",
                &[],
            )
            .await
            .unwrap()
            .into_iter()
            .map(|row| (row.get(0), row.get(1)))
            .collect();
        let mut expected_counts = vec![
            (expected.0.to_owned(), expected.1),
            ("retained_duplicate".to_owned(), 1),
        ];
        expected_counts.sort_unstable();
        assert_eq!(outcome_counts, expected_counts);
        client.batch_execute("COMMIT").await.unwrap();
        let empty = client
            .query_one(
                "SELECT status,next_unread_issue_id FROM threads WHERE id=185",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(empty.get::<_, String>(0), "completed");
        assert_eq!(empty.get::<_, Option<i32>>(1), None);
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
        assert_eq!(row.get::<_, i32>(5), 3);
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
    client
        .batch_execute("BEGIN; UPDATE threads SET global_series_mapping_id=NULL WHERE id=1021194")
        .await
        .unwrap();
    let error = client.batch_execute(&migration).await.unwrap_err();
    assert!(error
        .as_db_error()
        .unwrap()
        .message()
        .contains("first unmatched issue 22873"));
    client.batch_execute("ROLLBACK").await.unwrap();
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn checked_in_series_move_manifest_matches_reviewed_counts() {
    let db = support::Scratch::create().await;
    let client = db.client().await;
    let (manifest, _) =
        include_str!("../migrations/V20__reviewed_publishing_series_membership.sql")
            .split_once("-- Build reviewed source evidence")
            .unwrap();
    client.batch_execute("BEGIN").await.unwrap();
    client.batch_execute(manifest).await.unwrap();
    let row = client
        .query_one(
            "SELECT count(*),count(DISTINCT issue_id),
                count(*) FILTER (WHERE retain_duplicate),
                count(*) FILTER (WHERE NOT retain_duplicate),
                count(DISTINCT (r.volume,cv)) FILTER (WHERE NOT retain_duplicate),
                count(*) FILTER (WHERE d.volume IS NULL)
         FROM cv_move_manifest r LEFT JOIN cv_destinations d USING(volume)",
            &[],
        )
        .await
        .unwrap();
    let counts: Vec<i64> = (0..6).map(|index| row.get(index)).collect();
    assert_eq!(counts, [195, 195, 95, 100, 100, 0]);
    client.batch_execute("ROLLBACK").await.unwrap();
    drop(client);
    db.drop_database().await;
}
