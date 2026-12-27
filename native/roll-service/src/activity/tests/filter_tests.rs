//! Reader-visible History filtering: reader-local date bounds and owner scoping.

use super::*;

#[tokio::test]
async fn reader_local_date_filters_handle_dst_and_one_sided_ranges() {
    let (state, _db) = seeded_state(
        r#"
        INSERT INTO users (id, username) VALUES (1, 'reader');
        INSERT INTO events (id, type, timestamp, user_id, issue_number, context)
        VALUES (1, 'roll', '2026-11-01 05:30:00+00', 1, '1', '{}'),
               (2, 'roll', '2026-11-02 05:59:00+00', 1, '2', '{}'),
               (3, 'roll', '2026-11-02 06:01:00+00', 1, '3', '{}'),
               (4, 'roll', '2026-11-01 04:59:00+00', 1, '4', '{}');
        "#,
    )
    .await;

    // 2026-11-01 is a 25-hour America/Chicago day: 05:00Z through 06:00Z
    // the next day. Both boundary events stay on the reader's day.
    let dst_day = ActivityFilters {
        date_from: Some("2026-11-01".into()),
        date_to: Some("2026-11-01".into()),
        timezone: "America/Chicago".into(),
        ..ActivityFilters::default()
    };
    assert_eq!(
        ids(&all_pages_with_filters(&state, 1, 10, dst_day).await),
        vec![2, 1]
    );

    // Each one-sided branch is independent of the other.
    let from_only = ActivityFilters {
        date_from: Some("2026-11-02".into()),
        timezone: "America/Chicago".into(),
        ..ActivityFilters::default()
    };
    assert_eq!(
        ids(&all_pages_with_filters(&state, 1, 10, from_only).await),
        vec![3]
    );
    let to_only = ActivityFilters {
        date_to: Some("2026-11-01".into()),
        timezone: "America/Chicago".into(),
        ..ActivityFilters::default()
    };
    assert_eq!(
        ids(&all_pages_with_filters(&state, 1, 10, to_only).await),
        vec![2, 1, 4]
    );
}

#[tokio::test]
async fn reader_local_date_filters_resolve_midnight_and_validate_timezone() {
    let (state, _db) = seeded_state(
        r#"
        INSERT INTO users (id, username) VALUES (1, 'reader');
        INSERT INTO events (id, type, timestamp, user_id, issue_number, context)
        VALUES (1, 'roll', '2026-11-08 05:30:00+00', 1, '1', '{}'),
               (2, 'rate', '2026-11-08 06:30:00+00', 1, '2', '{}');
        "#,
    )
    .await;

    // 05:30 UTC is 2026-11-07 23:30 in Chicago; 06:30 UTC is already the
    // reader's 2026-11-08. A UTC-bound filter would include both.
    let chicago_day = ActivityFilters {
        date_from: Some("2026-11-08".into()),
        date_to: Some("2026-11-08".into()),
        timezone: "America/Chicago".into(),
        ..ActivityFilters::default()
    };
    assert_eq!(
        ids(&all_pages_with_filters(&state, 1, 10, chicago_day).await),
        vec![2]
    );
    let utc_day = ActivityFilters {
        date_from: Some("2026-11-08".into()),
        date_to: Some("2026-11-08".into()),
        ..ActivityFilters::default()
    };
    assert_eq!(
        ids(&all_pages_with_filters(&state, 1, 10, utc_day).await),
        vec![2, 1]
    );
    let chicago_range = ActivityFilters {
        date_from: Some("2026-11-07".into()),
        date_to: Some("2026-11-08".into()),
        timezone: "America/Chicago".into(),
        ..ActivityFilters::default()
    };
    assert_eq!(
        ids(&all_pages_with_filters(&state, 1, 10, chicago_range).await),
        vec![2, 1]
    );

    let bad_zone = ActivityFilters {
        date_from: Some("2026-11-08".into()),
        timezone: "Not/AZone".into(),
        ..ActivityFilters::default()
    };
    assert!(matches!(
        page_with_filters(&state, 1, 10, None, bad_zone).await,
        Err(ApiError::BadRequest(_))
    ));
}

#[tokio::test]
async fn filtered_activity_stays_owner_scoped() {
    let (state, _db) = seeded_state(PRODUCTION_SEQUENCE).await;
    let other_series = ActivityFilters {
        search: Some("Other Reader Series".into()),
        ..ActivityFilters::default()
    };
    assert!(all_pages_with_filters(&state, 1, 10, other_series.clone())
        .await
        .is_empty());
    assert_eq!(
        ids(&all_pages_with_filters(&state, 2, 1, other_series).await),
        vec![1050519, 1050518]
    );
}

/// The exact Activity reader statement has an index path for every physical
/// reader relation, including the two durable event-companion joins.
#[tokio::test]
async fn activity_reader_uses_index_paths() {
    let (state, _db) = seeded_state(PRODUCTION_SEQUENCE).await;
    let mut connection = db::checkout(&state).await.expect("test connection");
    let no_timestamp: Option<DateTime<Utc>> = None;
    let no_id: Option<i32> = None;
    let no_filter: Option<&str> = None;
    let guarded = ["events", "threads"];

    crate::test_support::index_path::assert_index_path(
        &mut connection,
        ACTIVITY_PAGE_SQL,
        &[
            &1i32,
            &no_timestamp,
            &no_id,
            &52i64,
            &no_filter,
            &no_filter,
            &no_filter,
            &no_filter,
            &no_filter,
            &"UTC",
        ],
        &guarded,
    )
    .await
    .expect("unfiltered Activity page must have index paths");

    let after = Some(
        DateTime::parse_from_rfc3339("2026-11-08T16:01:54.388Z")
            .unwrap()
            .with_timezone(&Utc),
    );
    crate::test_support::index_path::assert_index_path(
        &mut connection,
        ACTIVITY_PAGE_SQL,
        &[
            &1i32,
            &after,
            &Some(1050517i32),
            &22i64,
            &Some("Rolled"),
            &Some("Saga"),
            &Some("roll"),
            &Some("2026-11-08"),
            &Some("2026-11-08"),
            &"America/Chicago",
        ],
        &guarded,
    )
    .await
    .expect("filtered Activity continuation must have index paths");
}
