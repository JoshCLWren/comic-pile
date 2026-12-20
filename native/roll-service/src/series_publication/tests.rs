use super::*;
use crate::{config::Config, outbound::RecordingFakeOutbound, test_support::DB_LOCK};
use axum::http::{HeaderMap, StatusCode};
use bytes::Bytes;
use serde_json::json;

fn day(raw: &str) -> NaiveDate {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").expect("fixture day")
}

#[test]
fn release_gap_uses_the_series_own_cadence() {
    let days = [day("2024-01-01"), day("2024-02-01"), day("2024-03-01")];
    let active = release_gap(&days, day("2024-03-25"));
    assert_eq!(active.activity, "active");
    assert_eq!(active.gap_days, Some(30));
    let ended = release_gap(&days, day("2024-04-15"));
    assert_eq!(ended.activity, "inactive");
    assert_eq!(
        release_gap(&days[..1], day("2024-03-25")).activity,
        "unknown"
    );
    assert_eq!(release_gap(&[], day("2024-03-25")).activity, "unknown");
}

#[test]
fn display_maps_provider_status_then_fallback() {
    let base = PublicationRow {
        match_state: "matched".into(),
        provider_status: Some("Cancelled".into()),
        year_end: Some(2011),
        next_issue_number: None,
        next_store_date: None,
        next_foc_date: None,
        fallback_activity: Some("inactive".into()),
    };
    let ended = publication_display(&base).expect("display");
    assert_eq!(ended.status, "ended");
    assert_eq!(ended.label, "Ended");
    assert_eq!(ended.year_end, Some(2011));
    assert_eq!(ended.source, "metron");
    assert_eq!(ended.next_issue, None);

    let fallback = PublicationRow {
        provider_status: None,
        year_end: None,
        fallback_activity: Some("active".into()),
        ..base
    };
    let active = publication_display(&fallback).expect("display");
    assert_eq!(active.status, "probably_active");
    assert_eq!(active.label, "Probably active");
    assert_eq!(active.source, "comicvine_release_gap");
}

#[test]
fn display_carries_solicited_dates_independently() {
    let row = PublicationRow {
        match_state: "matched".into(),
        provider_status: Some("Ongoing".into()),
        year_end: None,
        next_issue_number: Some("26".into()),
        next_store_date: Some("2027-01-13".into()),
        next_foc_date: Some("2027-01-18".into()),
        fallback_activity: Some("inactive".into()),
    };
    let publication = publication_display(&row).expect("display");
    assert_eq!(publication.status, "ongoing");
    let next = publication.next_issue.expect("next issue");
    assert_eq!(next.issue_number, "26");
    assert_eq!(next.store_date.as_deref(), Some("2027-01-13"));
    assert_eq!(next.foc_date.as_deref(), Some("2027-01-18"));
}

/// Persists the mapping (including a no-match), then re-syncs idempotently:
/// the unchanged Metron `modified` stamp skips the issue call entirely.
#[tokio::test]
async fn refresh_persists_mapping_and_skips_unchanged_modified() {
    let _guard = DB_LOCK.lock().await;
    let database = crate::test_support::database_url().await;
    let fake = Arc::new(RecordingFakeOutbound::new());
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(database.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-series-publication-test".into()),
        _ => None,
    })
    .expect("publication test config");
    let state =
        Arc::new(AppState::with_outbound(config, fake.clone()).expect("publication test state"));
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (740410, 'publication-owner');
             INSERT INTO threads
               (id, user_id, title, issues_remaining, queue_position, status,
                total_issues, reading_progress)
             VALUES (740411, 740410, 'Absolute Batman', 0, 1, 'active', 2, 'in_progress');
             INSERT INTO issues
               (id, thread_id, issue_number, status, created_at, position, on_sale_date)
             VALUES (740412, 740411, '24', 'read', NOW(), 1, '2026-09-30'),
                    (740413, 740411, '25', 'read', NOW(), 2, '2026-10-28');
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (740414, 'comicvine', 'series', '4050-160294',
                     '{\"name\":\"Absolute Batman\",\"start_year\":2024}'::json, NOW(), NOW());
             INSERT INTO thread_external_series_mappings
               (thread_id, external_identity_id, status, created_at, updated_at)
             VALUES (740411, 740414, 'confirmed', NOW(), NOW());",
        )
        .await
        .expect("seed publication fixture");
    drop(connection);

    for body in [
        json!({"count": 1, "results": [{"id": 77, "cv_id": 160294}]}),
        json!({"id": 77, "status": "Ongoing", "issue_count": 27,
               "modified": "2026-12-01T00:00:00Z", "series_type": "standard"}),
        json!({"results": [
            {"number": "25", "store_date": "2026-10-28"},
            {"number": "26", "store_date": "2027-01-13", "foc_date": "2027-01-18"}
        ]}),
    ] {
        fake.push_ok(
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::from(body.to_string()),
        );
    }
    let first = refresh_for_user_at(&state, 740410, Some("TESTKEY"), day("2026-12-20"), None)
        .await
        .expect("first refresh");
    assert_eq!(first.matched, 1);
    assert_eq!(first.failed, 0);

    let connection = crate::db::checkout(&state)
        .await
        .expect("verify connection");
    let stored = connection
        .query_one(
            "SELECT match_state, provider_status, next_issue_number,
                    to_char(next_store_date, 'YYYY-MM-DD'),
                    to_char(next_foc_date, 'YYYY-MM-DD'), fallback_activity
             FROM series_publication_status WHERE thread_id = 740411",
            &[],
        )
        .await
        .expect("stored publication");
    assert_eq!(stored.get::<_, String>(0), "matched");
    assert_eq!(stored.get::<_, String>(1), "Ongoing");
    assert_eq!(stored.get::<_, String>(2), "26");
    assert_eq!(stored.get::<_, String>(3), "2027-01-13");
    assert_eq!(stored.get::<_, String>(4), "2027-01-18");
    assert_eq!(stored.get::<_, String>(5), "inactive");
    drop(connection);

    for body in [
        json!({"results": [{"id": 77, "cv_id": 160294}]}),
        json!({"id": 77, "status": "Ongoing", "modified": "2026-12-01T00:00:00Z"}),
    ] {
        fake.push_ok(
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::from(body.to_string()),
        );
    }
    let second = refresh_for_user_at(&state, 740410, Some("TESTKEY"), day("2026-12-20"), None)
        .await
        .expect("second refresh");
    assert_eq!(second.skipped, 1);
    assert_eq!(
        fake.calls().len(),
        5,
        "unchanged modified makes no issue call"
    );

    fake.push_ok(
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(json!({"count": 0, "results": []}).to_string()),
    );
    let third = refresh_for_user_at(&state, 740410, Some("TESTKEY"), day("2026-12-20"), None)
        .await
        .expect("third refresh");
    assert_eq!(third.missing, 1);
    let fourth = refresh_for_user_at(&state, 740410, Some("TESTKEY"), day("2026-12-20"), None)
        .await
        .expect("fourth refresh");
    assert_eq!(fourth.skipped, 1, "a fresh no-match is not re-queried");
    assert_eq!(fake.calls().len(), 6);
    let connection = crate::db::checkout(&state).await.expect("verify no-match");
    let match_state: String = connection
        .query_one(
            "SELECT match_state FROM series_publication_status WHERE thread_id = 740411",
            &[],
        )
        .await
        .expect("stored no-match")
        .get(0);
    assert_eq!(match_state, "none");
}

#[test]
fn volume_id_reads_the_comicvine_series_identity() {
    assert_eq!(volume_id("4050-160294"), Some(160294));
    assert_eq!(volume_id("160294"), Some(160294));
    assert_eq!(volume_id("not-a-volume"), None);
}
