//! Existing-mapping preservation, ambiguous equivalence, rerun no-ops, personal
//! row immutability and SQL/Rust edition-key parity.

use crate::fixtures::*;
use crate::helpers::*;
use crate::snapshots::*;
use comicpile_roll_service::comicvine_global_identity as gi;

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
        let params: [&(dyn tokio_postgres::types::ToSql + Sync); 3] = [&publisher, &title, &year];
        let sql: Option<String> = conn
            .query_one(
                "SELECT public.comicvine_series_edition_key($1, $2, $3)",
                &params,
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

#[tokio::test]
async fn preexisting_identity_on_another_edition_is_a_conflict_not_an_abort() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;
    // The same provider identities are already globally mapped to the "Batman"
    // edition by V14, while personal evidence attaches them to a second local
    // title. The unique identity_key must not abort the backfill: the existing
    // mapping stays and the second claim becomes an explicit conflict.
    Fixture {
        identities: vec![
            Identity {
                id: 9001,
                entity_type: "series",
                external_id: "cv-shared-series",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9101,
                entity_type: "issue",
                external_id: "cv-shared-issue",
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
                user_id: 1,
                title: "Batman Returns",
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

    conn.batch_execute(
        "INSERT INTO public.global_comicvine_series_mappings \
         (identity_key, external_identity_id, edition_key, publisher_key, volume_key, status, \
          provenance_source, evidence_json) \
         VALUES ('identity:comicvine:series:cv-shared-series', 9001, \
                 public.comicvine_series_edition_key('DC', 'Batman', 2016), \
                 'dc', 'batman::y2016', 'confirmed', 'pre-existing', '{}'::jsonb); \
         INSERT INTO public.global_comicvine_issue_mappings \
         (identity_key, external_identity_id, edition_key, series_mapping_id, publisher_key, \
          volume_key, issue_number_key, status, provenance_source, evidence_json) \
         VALUES ('identity:comicvine:issue:cv-shared-issue', 9101, \
                 public.comicvine_issue_edition_key('DC', 'Batman', 2016, '1'), \
                 (SELECT id FROM public.global_comicvine_series_mappings \
                  WHERE edition_key = public.comicvine_series_edition_key('DC', 'Batman', 2016)), \
                 'dc', 'batman::y2016', '1', 'confirmed', 'pre-existing', '{}'::jsonb)",
    )
    .await
    .unwrap();

    run_backfill(&admin).await;

    // The pre-existing global mappings are preserved and nothing new is added.
    assert_eq!(
        query_int(
            &conn,
            "SELECT count(*) FROM public.global_comicvine_series_mappings"
        )
        .await,
        1
    );
    assert_eq!(
        query_int(
            &conn,
            "SELECT count(*) FROM public.global_comicvine_issue_mappings"
        )
        .await,
        1
    );
    assert_eq!(
        query_text(
            &conn,
            "SELECT provenance_source FROM public.global_comicvine_series_mappings \
             WHERE external_identity_id = 9001",
        )
        .await,
        "pre-existing"
    );
    assert_eq!(
        query_text(
            &conn,
            "SELECT provenance_source FROM public.global_comicvine_issue_mappings \
             WHERE external_identity_id = 9101",
        )
        .await,
        "pre-existing"
    );

    // The second local title is recorded as ambiguous equivalence, and the
    // retained edition still links to its pre-existing mapping.
    assert_eq!(
        series_conflicts(&conn, "DC", "Batman Returns", Some(2016)).await,
        vec![(
            "cv-shared-series".to_string(),
            "ambiguous_equivalence".to_string()
        )]
    );
    assert_eq!(
        issue_conflicts(&conn, "DC", "Batman Returns", Some(2016), "1").await,
        vec![(
            "cv-shared-issue".to_string(),
            "ambiguous_equivalence".to_string()
        )]
    );
    let retained = series_mapping_id(&conn, "DC", "Batman", Some(2016))
        .await
        .expect("pre-existing series mapping");
    assert_eq!(thread_series_reference(&conn, 100).await, Some(retained));
    assert!(thread_series_reference(&conn, 101).await.is_none());
    assert_eq!(unaccounted_user_1_ids(&conn).await, 0);
}
