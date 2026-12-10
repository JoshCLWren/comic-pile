//! Annual/volume separation and conflicting user 1 confirmation handling.

use crate::fixtures::*;
use crate::helpers::*;
use crate::snapshots::*;

#[tokio::test]
async fn annuals_and_volume_runs_stay_distinct() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    Fixture {
        identities: vec![
            Identity {
                id: 9001,
                entity_type: "series",
                external_id: "cv-batman-2016",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9002,
                entity_type: "series",
                external_id: "cv-batman-1940",
                publisher: "DC",
                start_year: Some(1940),
            },
            Identity {
                id: 9003,
                entity_type: "series",
                external_id: "cv-batman-noyear",
                publisher: "DC",
                start_year: None,
            },
            Identity {
                id: 9101,
                entity_type: "issue",
                external_id: "cv-batman-2016-1",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9102,
                entity_type: "issue",
                external_id: "cv-batman-1940-1",
                publisher: "DC",
                start_year: Some(1940),
            },
            Identity {
                id: 9103,
                entity_type: "issue",
                external_id: "cv-batman-annual-1",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9104,
                entity_type: "issue",
                external_id: "cv-batman-noyear-1",
                publisher: "DC",
                start_year: None,
            },
        ],
        threads: vec![
            Thread {
                id: 100,
                user_id: 1,
                title: "Batman",
                queue_position: 1,
                last_rating: None,
                status: "active",
            },
            Thread {
                id: 101,
                user_id: 2,
                title: "Batman",
                queue_position: 1,
                last_rating: None,
                status: "active",
            },
            Thread {
                id: 102,
                user_id: 1,
                title: "Batman",
                queue_position: 2,
                last_rating: None,
                status: "active",
            },
        ],
        issues: vec![
            Issue {
                id: 1000,
                thread_id: 100,
                number: "1",
                position: 1,
                status: "unread",
                read_at: None,
            },
            Issue {
                id: 1001,
                thread_id: 101,
                number: "1",
                position: 1,
                status: "unread",
                read_at: None,
            },
            Issue {
                id: 1002,
                thread_id: 102,
                number: "1",
                position: 1,
                status: "unread",
                read_at: None,
            },
            Issue {
                id: 1003,
                thread_id: 100,
                number: "Annual 1",
                position: 2,
                status: "unread",
                read_at: None,
            },
        ],
        series: vec![
            SeriesMapping {
                id: 1,
                thread_id: 100,
                identity_id: 9001,
                status: "confirmed",
            },
            SeriesMapping {
                id: 2,
                thread_id: 101,
                identity_id: 9002,
                status: "confirmed",
            },
            SeriesMapping {
                id: 3,
                thread_id: 102,
                identity_id: 9003,
                status: "confirmed",
            },
        ],
        issue_mappings: vec![
            IssueMapping {
                id: 1,
                issue_id: 1000,
                identity_id: 9101,
                status: "confirmed",
            },
            IssueMapping {
                id: 2,
                issue_id: 1001,
                identity_id: 9102,
                status: "confirmed",
            },
            IssueMapping {
                id: 3,
                issue_id: 1002,
                identity_id: 9104,
                status: "confirmed",
            },
            IssueMapping {
                id: 4,
                issue_id: 1003,
                identity_id: 9103,
                status: "confirmed",
            },
        ],
    }
    .seed(&conn)
    .await;
    run_backfill(&admin).await;

    // Three volume runs (2016, 1940, no year) stay three distinct series.
    assert_eq!(
        query_int(
            &conn,
            "SELECT count(*) FROM public.global_comicvine_series_mappings"
        )
        .await,
        3
    );
    assert_eq!(
        query_int(
            &conn,
            "SELECT count(DISTINCT edition_key) FROM public.global_comicvine_series_mappings"
        )
        .await,
        3
    );
    // Issue "1" and "Annual 1" in the same thread stay distinct identities.
    assert_eq!(
        issue_winner(&conn, "DC", "Batman", Some(2016), "1")
            .await
            .as_deref(),
        Some("cv-batman-2016-1")
    );
    assert_eq!(
        issue_winner(&conn, "DC", "Batman", Some(2016), "Annual 1")
            .await
            .as_deref(),
        Some("cv-batman-annual-1")
    );
    assert_eq!(
        query_int(
            &conn,
            "SELECT count(*) FROM public.global_comicvine_issue_mappings"
        )
        .await,
        4
    );
    assert_eq!(
        query_int(
            &conn,
            "SELECT count(*) FROM public.global_comicvine_mapping_conflicts"
        )
        .await,
        0
    );
    assert_eq!(unaccounted_user_1_ids(&conn).await, 0);
}

async fn assert_conflicting_user_1_evidence() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    Fixture {
        identities: vec![
            Identity {
                id: 9001,
                entity_type: "series",
                external_id: "cv-owner-a",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9002,
                entity_type: "series",
                external_id: "cv-owner-b",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9101,
                entity_type: "issue",
                external_id: "cv-owner-issue-a",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9102,
                entity_type: "issue",
                external_id: "cv-owner-issue-b",
                publisher: "DC",
                start_year: Some(2016),
            },
        ],
        threads: vec![
            Thread {
                id: 100,
                user_id: 1,
                title: "Batman",
                queue_position: 1,
                last_rating: None,
                status: "active",
            },
            Thread {
                id: 102,
                user_id: 1,
                title: "Batman",
                queue_position: 2,
                last_rating: None,
                status: "active",
            },
        ],
        issues: vec![
            Issue {
                id: 1000,
                thread_id: 100,
                number: "1",
                position: 1,
                status: "unread",
                read_at: None,
            },
            Issue {
                id: 1002,
                thread_id: 102,
                number: "1",
                position: 1,
                status: "unread",
                read_at: None,
            },
        ],
        series: vec![
            SeriesMapping {
                id: 1,
                thread_id: 100,
                identity_id: 9001,
                status: "confirmed",
            },
            SeriesMapping {
                id: 2,
                thread_id: 102,
                identity_id: 9002,
                status: "confirmed",
            },
        ],
        issue_mappings: vec![
            IssueMapping {
                id: 1,
                issue_id: 1000,
                identity_id: 9101,
                status: "confirmed",
            },
            IssueMapping {
                id: 2,
                issue_id: 1002,
                identity_id: 9102,
                status: "confirmed",
            },
        ],
    }
    .seed(&conn)
    .await;

    // Pre-backfill reconciliation already reports the exact user 1 id set.
    let (pre_ids, pre_present): (Vec<String>, bool) = conn
        .query_one(
            "SELECT user_1_confirmed_external_ids, global_mapping_present \
             FROM public.global_comicvine_mapping_reconciliation_v \
             WHERE mapping_kind = 'series' \
               AND edition_key = public.comicvine_series_edition_key('DC', 'Batman', 2016)",
            &[],
        )
        .await
        .map(|row| (row.get(0), row.get(1)))
        .expect("pre-backfill reconciliation row");
    assert_eq!(
        pre_ids,
        vec!["cv-owner-a".to_string(), "cv-owner-b".to_string()]
    );
    assert!(!pre_present);
    // Pre-backfill the series and issue editions are both unaccounted.
    assert_eq!(unaccounted_user_1_ids(&conn).await, 2);

    run_backfill(&admin).await;

    // The lower personal mapping id is retained, the other is an explicit
    // conflict with evidence, and both reader threads point at the survivor.
    assert_eq!(
        series_winner(&conn, "DC", "Batman", Some(2016))
            .await
            .as_deref(),
        Some("cv-owner-a")
    );
    assert_eq!(
        series_conflicts(&conn, "DC", "Batman", Some(2016)).await,
        vec![(
            "cv-owner-b".to_string(),
            "conflicting_user_1_confirmation".to_string()
        )]
    );
    assert_eq!(
        issue_winner(&conn, "DC", "Batman", Some(2016), "1")
            .await
            .as_deref(),
        Some("cv-owner-issue-a")
    );
    assert_eq!(
        issue_conflicts(&conn, "DC", "Batman", Some(2016), "1").await,
        vec![(
            "cv-owner-issue-b".to_string(),
            "conflicting_user_1_confirmation".to_string()
        )]
    );
    let mapping_id = series_mapping_id(&conn, "DC", "Batman", Some(2016))
        .await
        .expect("retained mapping");
    assert_eq!(thread_series_reference(&conn, 100).await, Some(mapping_id));
    assert_eq!(thread_series_reference(&conn, 102).await, Some(mapping_id));

    // Reconciliation: every user 1 confirmed id is retained or explicitly
    // listed as an unresolved conflict.
    assert_eq!(unaccounted_user_1_ids(&conn).await, 0);
    let (retained, conflict_ids, unresolved, conflicts, personal, users, confirmed): (
        bool,
        Vec<String>,
        i32,
        String,
        i32,
        i32,
        i32,
    ) = conn
        .query_one(
            "SELECT retained_user_1_confirmed, unresolved_conflict_external_ids, \
                    unresolved_conflict_count, unresolved_conflicts::text, \
                    personal_mapping_count, distinct_user_count, confirmed_count \
             FROM public.global_comicvine_mapping_reconciliation_v \
             WHERE mapping_kind = 'series' \
               AND edition_key = public.comicvine_series_edition_key('DC', 'Batman', 2016)",
            &[],
        )
        .await
        .map(|row| {
            (
                row.get(0),
                row.get(1),
                row.get(2),
                row.get(3),
                row.get(4),
                row.get(5),
                row.get(6),
            )
        })
        .expect("post-backfill reconciliation row");
    assert!(retained);
    assert_eq!(conflict_ids, vec!["cv-owner-b".to_string()]);
    assert_eq!(unresolved, 1);
    assert!(conflicts.contains("conflicting_user_1_confirmation"));
    assert_eq!((personal, users, confirmed), (2, 1, 2));
}

#[tokio::test]
async fn conflicting_user_1_confirmations_are_recorded() {
    assert_conflicting_user_1_evidence().await;
}
