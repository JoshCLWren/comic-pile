//! Precedence: a user 1 confirmation wins regardless of insertion order, and
//! nonconfirmed evidence never displaces a confirmed mapping.

use crate::fixtures::*;
use crate::helpers::*;
use crate::snapshots::*;

async fn assert_conflict_precedence(user_1_id_first: bool) {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    two_user_batman(user_1_id_first).seed(&conn).await;
    run_backfill(&admin).await;

    // User 1's confirmation wins regardless of insertion order, for the series
    // and for the issue, and the losing confirmation is kept as a conflict.
    assert_eq!(
        series_winner(&conn, "DC", "Batman", Some(2016))
            .await
            .as_deref(),
        Some("cv-series-1")
    );
    assert_eq!(
        issue_winner(&conn, "DC", "Batman", Some(2016), "1")
            .await
            .as_deref(),
        Some("cv-issue-1")
    );
    assert_eq!(
        series_conflicts(&conn, "DC", "Batman", Some(2016)).await,
        vec![(
            "cv-series-2".to_string(),
            "conflicting_confirmation".to_string()
        )]
    );
    assert_eq!(
        issue_conflicts(&conn, "DC", "Batman", Some(2016), "1").await,
        vec![(
            "cv-issue-2".to_string(),
            "conflicting_confirmation".to_string()
        )]
    );

    // Agreeing confirmations collapse onto one mapping without a conflict.
    assert_eq!(
        series_winner(&conn, "DC", "Superman", Some(2016))
            .await
            .as_deref(),
        Some("cv-series-3")
    );
    assert!(series_conflicts(&conn, "DC", "Superman", Some(2016))
        .await
        .is_empty());
    assert_eq!(
        query_int(
            &conn,
            "SELECT count(*) FROM public.global_comicvine_series_mappings"
        )
        .await,
        2
    );
    assert_eq!(
        query_int(
            &conn,
            "SELECT count(*) FROM public.global_comicvine_issue_mappings"
        )
        .await,
        2
    );

    // Both users' personal rows reference the retained canonical mapping.
    let batman_series = series_mapping_id(&conn, "DC", "Batman", Some(2016))
        .await
        .expect("batman series mapping");
    assert_eq!(
        thread_series_reference(&conn, 100).await,
        Some(batman_series)
    );
    assert_eq!(
        thread_series_reference(&conn, 101).await,
        Some(batman_series)
    );
    let batman_issue = issue_mapping_id(&conn, "DC", "Batman", Some(2016), "1")
        .await
        .expect("batman issue mapping");
    assert_eq!(
        issue_mapping_reference(&conn, 1000).await,
        Some(batman_issue)
    );
    assert_eq!(
        issue_mapping_reference(&conn, 1001).await,
        Some(batman_issue)
    );

    assert_eq!(unaccounted_user_1_ids(&conn).await, 0);
}

#[tokio::test]
async fn user_1_confirmation_wins_when_inserted_first() {
    assert_conflict_precedence(true).await;
}

#[tokio::test]
async fn user_1_confirmation_wins_when_inserted_last() {
    assert_conflict_precedence(false).await;
}

#[tokio::test]
async fn agreeing_confirmations_are_kept_once_without_conflicts() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    Fixture {
        identities: vec![
            Identity {
                id: 9001,
                entity_type: "series",
                external_id: "cv-series-1",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9101,
                entity_type: "issue",
                external_id: "cv-issue-1",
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
                last_rating: Some(4.5),
                status: "active",
            },
            Thread {
                id: 101,
                user_id: 2,
                title: "Batman",
                queue_position: 1,
                last_rating: Some(3.0),
                status: "active",
            },
        ],
        issues: vec![
            Issue {
                id: 1000,
                thread_id: 100,
                number: "1",
                position: 1,
                status: "read",
                read_at: Some(FIXED_TS),
            },
            Issue {
                id: 1001,
                thread_id: 101,
                number: "1",
                position: 1,
                status: "read",
                read_at: Some(FIXED_TS),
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
                identity_id: 9001,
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
                identity_id: 9101,
                status: "confirmed",
            },
        ],
    }
    .seed(&conn)
    .await;
    run_backfill(&admin).await;

    assert_eq!(
        series_winner(&conn, "DC", "Batman", Some(2016))
            .await
            .as_deref(),
        Some("cv-series-1")
    );
    assert_eq!(
        issue_winner(&conn, "DC", "Batman", Some(2016), "1")
            .await
            .as_deref(),
        Some("cv-issue-1")
    );
    assert!(series_conflicts(&conn, "DC", "Batman", Some(2016))
        .await
        .is_empty());
    assert!(issue_conflicts(&conn, "DC", "Batman", Some(2016), "1")
        .await
        .is_empty());
    assert_eq!(
        query_int(
            &conn,
            "SELECT count(*) FROM public.global_comicvine_series_mappings"
        )
        .await,
        1
    );
    assert_eq!(unaccounted_user_1_ids(&conn).await, 0);
}

#[tokio::test]
async fn nonconfirmed_user_1_evidence_never_displaces_a_confirmed_mapping() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    Fixture {
        identities: vec![
            Identity {
                id: 9001,
                entity_type: "series",
                external_id: "cv-series-confirmed",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9002,
                entity_type: "series",
                external_id: "cv-series-candidate",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9011,
                entity_type: "series",
                external_id: "cv-owner-confirmed",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9012,
                entity_type: "series",
                external_id: "cv-other-candidate",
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
                title: "Superman",
                queue_position: 2,
                last_rating: None,
                status: "active",
            },
            Thread {
                id: 103,
                user_id: 2,
                title: "Superman",
                queue_position: 2,
                last_rating: None,
                status: "active",
            },
        ],
        issues: vec![],
        series: vec![
            SeriesMapping {
                id: 1,
                thread_id: 100,
                identity_id: 9002,
                status: "candidate",
            },
            SeriesMapping {
                id: 2,
                thread_id: 101,
                identity_id: 9001,
                status: "confirmed",
            },
            SeriesMapping {
                id: 3,
                thread_id: 102,
                identity_id: 9011,
                status: "confirmed",
            },
            SeriesMapping {
                id: 4,
                thread_id: 103,
                identity_id: 9012,
                status: "candidate",
            },
        ],
        issue_mappings: vec![],
    }
    .seed(&conn)
    .await;
    run_backfill(&admin).await;

    // A confirmed mapping from the other user outranks user 1's candidate.
    assert_eq!(
        series_winner(&conn, "DC", "Batman", Some(2016))
            .await
            .as_deref(),
        Some("cv-series-confirmed")
    );
    // A confirmed user 1 mapping still outranks the other user's candidate.
    assert_eq!(
        series_winner(&conn, "DC", "Superman", Some(2016))
            .await
            .as_deref(),
        Some("cv-owner-confirmed")
    );
    let status: String = query_text(
        &conn,
        "SELECT status FROM public.global_comicvine_series_mappings \
         WHERE edition_key = public.comicvine_series_edition_key('DC', 'Batman', 2016)",
    )
    .await;
    assert_eq!(status, "confirmed");
    // Nonconfirmed evidence is not recorded as a confirmed conflict.
    assert!(series_conflicts(&conn, "DC", "Batman", Some(2016))
        .await
        .is_empty());
    assert_eq!(unaccounted_user_1_ids(&conn).await, 0);
}

#[tokio::test]
async fn backfill_handles_no_user_1_mapping() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    Fixture {
        identities: vec![Identity {
            id: 9002,
            entity_type: "series",
            external_id: "cv-other-only",
            publisher: "DC",
            start_year: Some(2016),
        }],
        threads: vec![Thread {
            id: 101,
            user_id: 2,
            title: "Batman",
            queue_position: 1,
            last_rating: None,
            status: "active",
        }],
        issues: vec![],
        series: vec![SeriesMapping {
            id: 2,
            thread_id: 101,
            identity_id: 9002,
            status: "confirmed",
        }],
        issue_mappings: vec![],
    }
    .seed(&conn)
    .await;
    run_backfill(&admin).await;

    assert_eq!(
        series_winner(&conn, "DC", "Batman", Some(2016))
            .await
            .as_deref(),
        Some("cv-other-only")
    );
    let mapping_id = series_mapping_id(&conn, "DC", "Batman", Some(2016))
        .await
        .expect("other-user mapping");
    assert_eq!(thread_series_reference(&conn, 101).await, Some(mapping_id));
    assert_eq!(unaccounted_user_1_ids(&conn).await, 0);
    let confirmed_ids: Vec<String> = conn
        .query_one(
            "SELECT user_1_confirmed_external_ids \
             FROM public.global_comicvine_mapping_reconciliation_v \
             WHERE mapping_kind = 'series' \
               AND edition_key = public.comicvine_series_edition_key('DC', 'Batman', 2016)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(confirmed_ids.is_empty());
}
