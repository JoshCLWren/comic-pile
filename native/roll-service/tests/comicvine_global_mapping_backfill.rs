#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6517: backfill global ComicVine mappings with user 1 precedence (DB-backed).
//!
//! Covers the owner decision of 2026-12-03 with two users and identical comics:
//! agreeing/conflicting confirmations in both insertion orders, nonconfirmed
//! evidence, no user 1 mapping, annual/volume ambiguity, conflicting user 1
//! evidence, an already-effective mapping, idempotent reruns, reconciliation
//! accounting for every user 1 confirmed ComicVine id, and byte-identical
//! personal reader rows.

use comicpile_roll_service::comicvine_global_identity as gi;
use comicpile_roll_service::{config::Config, test_support, AppState};
use deadpool_postgres::Object;
use std::sync::Arc;

#[path = "support/global_mapping_fixtures.rs"]
mod fixtures;
use fixtures::{
    global_snapshot, personal_reference_snapshot, personal_snapshot, query_int, query_text,
    reconciliation_snapshot, run_backfill, seed_personal_state, two_user_batman, Fixture, Identity,
    Issue, IssueMapping, SeriesMapping, Thread,
};

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn admin_connection() -> Object {
    let url = test_support::process_admin_url();
    let state = AppState::new(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            _ => None,
        })
        .unwrap(),
    )
    .unwrap();
    state.pool.get().await.unwrap()
}

async fn series_winner(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
) -> Option<String> {
    conn.query_opt(
        "SELECT ei.external_id::text FROM public.global_comicvine_series_mappings gm \
         JOIN public.external_identities ei ON ei.id = gm.external_identity_id \
         WHERE gm.edition_key = public.comicvine_series_edition_key($1, $2, $3)",
        &[&publisher, &title, &year],
    )
    .await
    .unwrap()
    .map(|row| row.get(0))
}

async fn issue_winner(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
    number: &str,
) -> Option<String> {
    conn.query_opt(
        "SELECT ei.external_id::text FROM public.global_comicvine_issue_mappings gim \
         JOIN public.external_identities ei ON ei.id = gim.external_identity_id \
         WHERE gim.edition_key = public.comicvine_issue_edition_key($1, $2, $3, $4)",
        &[&publisher, &title, &year, &number],
    )
    .await
    .unwrap()
    .map(|row| row.get(0))
}

async fn series_conflicts(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
) -> Vec<(String, String)> {
    conn.query(
        "SELECT cei.external_id::text, c.reason \
         FROM public.global_comicvine_mapping_conflicts c \
         JOIN public.external_identities cei ON cei.id = c.competing_external_identity_id \
         WHERE c.mapping_kind = 'series' \
           AND c.edition_key = public.comicvine_series_edition_key($1, $2, $3) \
         ORDER BY cei.external_id::text",
        &[&publisher, &title, &year],
    )
    .await
    .unwrap()
    .into_iter()
    .map(|row| (row.get(0), row.get(1)))
    .collect()
}

async fn issue_conflicts(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
    number: &str,
) -> Vec<(String, String)> {
    conn.query(
        "SELECT cei.external_id::text, c.reason \
         FROM public.global_comicvine_mapping_conflicts c \
         JOIN public.external_identities cei ON cei.id = c.competing_external_identity_id \
         WHERE c.mapping_kind = 'issue' \
           AND c.edition_key = public.comicvine_issue_edition_key($1, $2, $3, $4) \
         ORDER BY cei.external_id::text",
        &[&publisher, &title, &year, &number],
    )
    .await
    .unwrap()
    .into_iter()
    .map(|row| (row.get(0), row.get(1)))
    .collect()
}

async fn series_mapping_id(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
) -> Option<i32> {
    conn.query_opt(
        "SELECT id FROM public.global_comicvine_series_mappings \
         WHERE edition_key = public.comicvine_series_edition_key($1, $2, $3)",
        &[&publisher, &title, &year],
    )
    .await
    .unwrap()
    .map(|row| row.get(0))
}

async fn issue_mapping_id(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
    number: &str,
) -> Option<i32> {
    conn.query_opt(
        "SELECT id FROM public.global_comicvine_issue_mappings \
         WHERE edition_key = public.comicvine_issue_edition_key($1, $2, $3, $4)",
        &[&publisher, &title, &year, &number],
    )
    .await
    .unwrap()
    .map(|row| row.get(0))
}

async fn thread_series_reference(conn: &Object, thread_id: i32) -> Option<i32> {
    conn.query_opt(
        "SELECT global_series_mapping_id FROM public.threads WHERE id = $1",
        &[&thread_id],
    )
    .await
    .unwrap()
    .map(|row| row.get(0))
}

async fn issue_mapping_reference(conn: &Object, issue_id: i32) -> Option<i32> {
    conn.query_opt(
        "SELECT global_issue_mapping_id FROM public.issues WHERE id = $1",
        &[&issue_id],
    )
    .await
    .unwrap()
    .map(|row| row.get(0))
}

async fn unaccounted_user_1_ids(conn: &Object) -> i64 {
    query_int(
        conn,
        "SELECT count(*) FROM public.global_comicvine_mapping_reconciliation_v \
         WHERE NOT all_user_1_confirmed_accounted_for",
    )
    .await
}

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
                read_at: Some(fixtures::FIXED_TS),
            },
            Issue {
                id: 1001,
                thread_id: 101,
                number: "1",
                position: 1,
                status: "read",
                read_at: Some(fixtures::FIXED_TS),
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

#[tokio::test]
async fn existing_effective_mapping_is_preserved() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    two_user_batman(true).seed(&conn).await;
    // Pre-existing canonical mapping for the same edition, from an identity the
    // personal tables do not carry.
    conn.batch_execute(
        "INSERT INTO public.external_identities \
         (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES (9009, 'comicvine', 'series', 'cv-existing', \
                 '{\"publisher\":\"DC\",\"start_year\":\"2016\"}'::json, \
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'); \
         INSERT INTO public.global_comicvine_series_mappings \
         (identity_key, external_identity_id, edition_key, publisher_key, volume_key, status, \
          provenance_source, evidence_json) \
         VALUES ('identity:comicvine:series:cv-existing', 9009, \
                 public.comicvine_series_edition_key('DC', 'Batman', 2016), \
                 'dc', 'batman::y2016', 'confirmed', 'pre-existing', '{\"seed\":true}'::jsonb)",
    )
    .await
    .unwrap();

    run_backfill(&admin).await;

    assert_eq!(
        series_winner(&conn, "DC", "Batman", Some(2016))
            .await
            .as_deref(),
        Some("cv-existing")
    );
    assert_eq!(
        query_text(
            &conn,
            "SELECT provenance_source FROM public.global_comicvine_series_mappings \
             WHERE edition_key = public.comicvine_series_edition_key('DC', 'Batman', 2016)"
        )
        .await,
        "pre-existing"
    );
    // Both conflicting confirmations are retained as conflicts, and user 1's id
    // is explicitly accounted for instead of silently displacing the mapping.
    let conflicts = series_conflicts(&conn, "DC", "Batman", Some(2016)).await;
    assert_eq!(conflicts.len(), 2);
    assert!(conflicts.iter().any(|(id, _)| id == "cv-series-1"));
    assert!(conflicts.iter().any(|(id, _)| id == "cv-series-2"));
    assert_eq!(unaccounted_user_1_ids(&conn).await, 0);
}

#[tokio::test]
async fn ambiguous_equivalence_is_recorded_instead_of_aborting() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    // The same ComicVine volume is attached to two local titles, which normalize
    // to two different edition keys.
    Fixture {
        identities: vec![Identity {
            id: 9001,
            entity_type: "series",
            external_id: "cv-shared-volume",
            publisher: "DC",
            start_year: Some(2016),
        }],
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
                title: "Batman Returns",
                queue_position: 1,
                last_rating: None,
                status: "active",
            },
        ],
        issues: vec![],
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
        issue_mappings: vec![],
    }
    .seed(&conn)
    .await;

    run_backfill(&admin).await;

    // One mapping per provider identity (schema constraint), user 1's edition
    // retained; the other edition is an explicit unresolved conflict.
    assert_eq!(
        query_int(
            &conn,
            "SELECT count(*) FROM public.global_comicvine_series_mappings"
        )
        .await,
        1
    );
    let retained = series_mapping_id(&conn, "DC", "Batman", Some(2016))
        .await
        .expect("retained edition");
    assert_eq!(thread_series_reference(&conn, 100).await, Some(retained));
    assert!(series_mapping_id(&conn, "DC", "Batman Returns", Some(2016))
        .await
        .is_none());
    assert_eq!(
        series_conflicts(&conn, "DC", "Batman Returns", Some(2016)).await,
        vec![(
            "cv-shared-volume".to_string(),
            "ambiguous_equivalence".to_string()
        )]
    );
    let (present, conflict_count, accounted): (bool, i32, bool) = conn
        .query_one(
            "SELECT global_mapping_present, unresolved_conflict_count, \
                    all_user_1_confirmed_accounted_for \
             FROM public.global_comicvine_mapping_reconciliation_v \
             WHERE mapping_kind = 'series' \
               AND edition_key = public.comicvine_series_edition_key('DC', 'Batman Returns', 2016)",
            &[],
        )
        .await
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .expect("ambiguous edition reconciliation row");
    assert!(!present);
    assert_eq!(conflict_count, 1);
    assert!(accounted);
    assert_eq!(unaccounted_user_1_ids(&conn).await, 0);
}

#[tokio::test]
async fn rerunning_the_backfill_is_a_noop() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    two_user_batman(true).seed(&conn).await;
    run_backfill(&admin).await;

    let global_before = global_snapshot(&conn).await;
    let references_before = personal_reference_snapshot(&conn).await;
    let reconciliation_before = reconciliation_snapshot(&conn).await;
    assert!(
        query_int(
            &conn,
            "SELECT count(*) FROM public.global_comicvine_mapping_conflicts"
        )
        .await
            > 0,
        "fixture must record at least one conflict"
    );

    run_backfill(&admin).await;

    assert_eq!(global_snapshot(&conn).await, global_before);
    assert_eq!(personal_reference_snapshot(&conn).await, references_before);
    assert_eq!(reconciliation_snapshot(&conn).await, reconciliation_before);
}

#[tokio::test]
async fn personal_rows_are_byte_identical_before_and_after() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    two_user_batman(true).seed(&conn).await;
    seed_personal_state(&conn).await;

    let before = personal_snapshot(&conn).await;
    run_backfill(&admin).await;
    let after_first = personal_snapshot(&conn).await;
    run_backfill(&admin).await;
    let after_second = personal_snapshot(&conn).await;

    assert_eq!(after_first, before, "backfill rewrote personal rows");
    assert_eq!(after_second, before, "rerun rewrote personal rows");
    // The backfill still linked the personal rows to the canonical mappings.
    assert!(thread_series_reference(&conn, 100).await.is_some());
    assert!(thread_series_reference(&conn, 101).await.is_some());
    assert!(issue_mapping_reference(&conn, 1000).await.is_some());
}

#[tokio::test]
async fn sql_edition_keys_match_rust_derivations() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let _admin = admin_connection().await;

    for label in [
        "1",
        "01",
        "1.0",
        "Annual 1",
        "annual #1",
        "Special",
        "Special 2",
        "1.MU",
        "1/2",
        "½",
        "1A",
        "1a",
        "1,000",
        "0",
        "10",
        "2",
        "",
        "  ",
    ] {
        let sql: Option<String> = conn
            .query_one(
                "SELECT public.comicvine_issue_edition_key('Marvel', 'Amazing Spider-Man', 1963, $1)",
                &[&label],
            )
            .await
            .unwrap()
            .get(0);
        let rust = gi::issue_edition_key(Some("Marvel"), "Amazing Spider-Man", Some(1963), label);
        assert_eq!(sql, rust, "issue edition key drifted for label {label:?}");
    }
    for (publisher, title, year) in [
        ("DC", "Batman", Some(2016)),
        ("DC", "Batman", Some(1940)),
        ("DC", "Batman", None),
        ("DC", "Batman (2016)", None),
        ("DC & Co", "Batman", Some(2016)),
        ("DC", "", Some(2016)),
    ] {
        let sql: Option<String> = conn
            .query_one(
                "SELECT public.comicvine_series_edition_key($1, $2, $3)",
                &[&publisher, &title, &year],
            )
            .await
            .unwrap()
            .get(0);
        let rust = gi::series_edition_key(Some(publisher), title, year);
        assert_eq!(
            sql, rust,
            "series edition key drifted for {title:?}/{year:?}"
        );
    }
    // "Batman (2016)" without a metadata year and "Batman" with a 2016 run are
    // the same canonical volume; a different run is not.
    let embedded: Option<String> = conn
        .query_one(
            "SELECT public.comicvine_series_edition_key('DC', 'Batman (2016)', NULL)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        embedded,
        gi::series_edition_key(Some("DC"), "Batman", Some(2016))
    );
}
