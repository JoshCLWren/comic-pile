use super::*;
use crate::{config::Config, outbound::RecordingFakeOutbound, test_support::DB_LOCK};
use axum::http::{HeaderMap, StatusCode};
use bytes::Bytes;
use serde_json::json;

fn release_gap(days: &[NaiveDate], latest_store: Option<NaiveDate>, today: NaiveDate) -> ReleaseGap {
    super::release_gap(
        days,
        latest_store,
        today,
        &crate::config::PublicationPolicy::default(),
    )
}

fn day(raw: &str) -> NaiveDate {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").expect("fixture day")
}

#[test]
fn release_gap_uses_the_series_own_cadence() {
    let days = [day("2024-01-01"), day("2024-02-01"), day("2024-03-01")];
    let active = release_gap(&days, None, day("2024-03-25"));
    assert_eq!(active.activity, "active");
    assert_eq!(active.gap_days, Some(30));
    assert_eq!(release_gap(&days, None, day("2024-06-16")).activity, "active");
    assert_eq!(release_gap(&days, None, day("2025-03-25")).activity, "unknown");
    let singleton = [day("2026-12-16")];
    let today = day("2027-01-01");
    assert_eq!(release_gap(&singleton, None, today).activity, "unknown");
    assert_eq!(release_gap(&singleton, Some(singleton[0]), today).activity, "active");
    assert_eq!(
        release_gap(&singleton, Some(singleton[0]), day("2027-03-01")).activity,
        "unknown"
    );
    assert_eq!(release_gap(&[], None, day("2024-03-25")).activity, "unknown");
    let saga = [day("2025-03-19")];
    let cutoff = i64::from(crate::config::PublicationPolicy::default().inactive_after_days);
    assert_eq!(
        release_gap(&saga, None, saga[0] + chrono::Duration::days(cutoff - 1)).activity,
        "unknown"
    );
    assert_eq!(
        release_gap(&saga, None, saga[0] + chrono::Duration::days(cutoff)).activity,
        "inactive"
    );
    let custom = crate::config::PublicationPolicy {
        inactive_after_days: 400,
        ..Default::default()
    };
    assert_eq!(
        super::release_gap(
            &saga,
            None,
            saga[0] + chrono::Duration::days(400),
            &custom
        )
        .activity,
        "inactive"
    );
    let long_run: Vec<_> = (0..12)
        .map(|i| day("2025-01-01") + chrono::Duration::days(i * 28))
        .collect();
    let last = *long_run.last().expect("12 release dates");
    assert_eq!(
        release_gap(&long_run, None, last + chrono::Duration::days(163)).activity,
        "active"
    );
    assert_eq!(
        release_gap(&long_run, None, last + chrono::Duration::days(181)).activity,
        "unknown"
    );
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

/// Persists the mapping across an empty lookup and re-syncs idempotently:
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
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (740415, 'comicvine', 'issue', '4000-740415',
                     '{\"volume_id\":160294,\"issue_number\":\"26\",\"store_date\":\"2026-12-09\"}'::json,
                     NOW(), NOW()),
                    (740416, 'comicvine', 'issue', '4000-740416',
                     '{\"volume_id\":160294,\"issue_number\":\"25\",\"store_date\":\"2026-10-28\"}'::json,
                     NOW(), NOW()),
                    (740417, 'comicvine', 'issue', '4000-740417',
                     '{\"volume_id\":160295,\"issue_number\":\"26\",\"store_date\":\"2026-12-19\"}'::json,
                     NOW(), NOW());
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
    let first = refresh_for_user_at(&state, 740410, Some("TESTKEY"), day("2026-12-20"), None, false)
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
                    to_char(next_foc_date, 'YYYY-MM-DD'), fallback_activity,
                    to_char(fallback_newest_store_date, 'YYYY-MM-DD')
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
    assert_eq!(stored.get::<_, String>(5), "active");
    assert_eq!(stored.get::<_, String>(6), "2026-12-09");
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
    let second = refresh_for_user_at(&state, 740410, Some("TESTKEY"), day("2026-12-20"), None, false)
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
    let third = refresh_for_user_at(&state, 740410, Some("TESTKEY"), day("2026-12-20"), None, false)
        .await
        .expect("third refresh");
    assert_eq!(third.skipped, 1);
    assert_eq!(fake.calls().len(), 6);
    let connection = crate::db::checkout(&state).await.expect("verify retained match");
    let row = connection
        .query_one(
            "SELECT match_state, provider_status, next_issue_number
             FROM series_publication_status WHERE thread_id = 740411",
            &[],
        )
        .await
        .expect("retained match");
    assert_eq!(row.get::<_, String>(0), "matched");
    assert_eq!(row.get::<_, String>(1), "Ongoing");
    assert_eq!(row.get::<_, String>(2), "26");
    connection
        .execute("DELETE FROM series_publication_status WHERE thread_id = 740411", &[])
        .await
        .expect("reset fixture mapping");
    drop(connection);
    fake.push_ok(
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(json!({"count": 0, "results": []}).to_string()),
    );
    let absent = refresh_for_user_at(&state, 740410, Some("TESTKEY"), day("2026-12-20"), None, false)
        .await
        .expect("first no-match");
    assert_eq!(absent.missing, 1);
    let retry = refresh_for_user_at(&state, 740410, Some("TESTKEY"), day("2026-12-20"), None, false)
        .await
        .expect("cached no-match");
    assert_eq!(retry.skipped, 1);
    assert_eq!(fake.calls().len(), 7);
    let connection = crate::db::checkout(&state).await.expect("verify old series gate");
    connection
        .execute(
            "UPDATE series_publication_status SET fallback_activity = 'inactive',
             fallback_newest_store_date = '2026-12-09'
             WHERE thread_id = 740411",
            &[],
        )
        .await
        .expect("seed ended fallback");
    let as_of = day("2029-01-01");
    let routine = connection
        .query(
            sql::SERIES_SQL,
            &[
                &740410_i32,
                &MAX_SERIES_PER_REFRESH,
                &as_of,
                &false,
                &state.publication_policy.inactive_after_days,
                &NO_MATCH_RECHECK_DAYS,
            ],
        )
        .await
        .expect("routine batch");
    let manual = connection
        .query(
            sql::SERIES_SQL,
            &[
                &740410_i32,
                &MAX_SERIES_PER_REFRESH,
                &as_of,
                &true,
                &state.publication_policy.inactive_after_days,
                &NO_MATCH_RECHECK_DAYS,
            ],
        )
        .await
        .expect("manual batch");
    assert!(routine.is_empty());
    assert_eq!(manual.len(), 1);
}

#[test]
fn volume_id_reads_the_comicvine_series_identity() {
    assert_eq!(volume_id("4050-160294"), Some(160294));
    assert_eq!(volume_id("160294"), Some(160294));
    assert_eq!(volume_id("not-a-volume"), None);
}

/// Seeds `count` threads owned by `user_id`, each with one confirmed
/// ComicVine series identity. Thread ids start at `first_thread`; identity ids
/// are `first_thread + 100 + offset`, so the batch order is the seed order.
async fn seed_confirmed_series(state: &Arc<AppState>, user_id: i32, first_thread: i32, count: i32) {
    let connection = crate::db::checkout(state).await.expect("seed connection");
    let mut statements = format!(
        "INSERT INTO users (id, username) VALUES ({user_id}, 'publication-rotation-owner');"
    );
    for offset in 0..count {
        let thread_id = first_thread + offset;
        let identity_id = first_thread + 100 + offset;
        statements.push_str(&format!(
            "INSERT INTO threads
               (id, user_id, title, issues_remaining, queue_position, status,
                total_issues, reading_progress)
             VALUES ({thread_id}, {user_id}, 'Rotation {offset}', 0, {position}, 'active', 0,
                     'in_progress');
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ({identity_id}, 'comicvine', 'series', '4050-{thread_id}', '{{}}'::json,
                     NOW(), NOW());
             INSERT INTO thread_external_series_mappings
               (thread_id, external_identity_id, status, created_at, updated_at)
             VALUES ({thread_id}, {identity_id}, 'confirmed', NOW(), NOW());",
            position = offset + 1,
        ));
    }
    connection
        .batch_execute(&statements)
        .await
        .expect("seed rotation fixture");
}

/// Queues one Metron exchange: the ComicVine id resolves to series 77, whose
/// unchanged `modified` stamp is what makes a later batch skip it. The issue
/// call is queued only when the refresh reaches it.
fn push_metron_series(fake: &RecordingFakeOutbound, with_issues: bool) {
    for body in [
        json!({"count": 1, "results": [{"id": 77, "cv_id": 160294}]}),
        json!({"id": 77, "status": "Ongoing", "modified": "2026-12-01T00:00:00Z",
               "series_type": "standard"}),
    ] {
        fake.push_ok(
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::from(body.to_string()),
        );
    }
    if with_issues {
        fake.push_ok(
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::from(json!({"results": []}).to_string()),
        );
    }
}

/// Six matched series, all with an unchanged Metron `modified` stamp. The
/// first batch takes the five oldest; advancing their cursor on the skip is
/// what lets the second batch reach the sixth instead of re-selecting the same
/// five forever.
#[tokio::test]
async fn refresh_rotation_rechecks_unchanged_series_beyond_the_first_batch() {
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
    seed_confirmed_series(&state, 740450, 740451, 6).await;
    let connection = crate::db::checkout(&state)
        .await
        .expect("rotation seed connection");
    let mut statements = String::new();
    for offset in 0..6 {
        let checked_at = if offset == 5 {
            "2026-12-10T00:00:00Z"
        } else {
            "2026-12-01T00:00:00Z"
        };
        statements.push_str(&format!(
            "INSERT INTO series_publication_status
               (thread_id, external_identity_id, match_state, metron_series_id,
                provider_status, provider_modified_at, checked_at)
             VALUES ({thread}, {identity}, 'matched', 77, 'Ongoing',
                     '2026-12-01T00:00:00Z', '{checked_at}');",
            thread = 740451 + offset,
            identity = 740551 + offset,
        ));
    }
    connection
        .batch_execute(&statements)
        .await
        .expect("seed rotation rows");
    drop(connection);

    for _ in 0..MAX_SERIES_PER_REFRESH as usize {
        push_metron_series(&fake, false);
    }
    let first = refresh_for_user_at(&state, 740450, Some("TESTKEY"), day("2026-12-20"), None, false)
        .await
        .expect("first rotation refresh");
    assert_eq!(first.checked, 5);
    assert_eq!(first.skipped, 5);
    fake.clear();
    for _ in 0..MAX_SERIES_PER_REFRESH as usize {
        push_metron_series(&fake, false);
    }
    let second = refresh_for_user_at(&state, 740450, Some("TESTKEY"), day("2026-12-20"), None, false)
        .await
        .expect("second rotation refresh");
    assert_eq!(second.checked, 5);
    assert!(
        fake.calls()
            .iter()
            .any(|call| call.path.contains("cv_id=740456")),
        "the sixth series is rechecked after the first five advance on skip"
    );
}

/// Without a Metron key every series gets a fallback row, and the rotation
/// still reaches the series beyond the first batch instead of re-writing the
/// same five forever.
#[tokio::test]
async fn refresh_rotation_fills_fallback_rows_for_every_series_without_metron() {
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
    seed_confirmed_series(&state, 740460, 740461, 6).await;

    for _ in 0..2 {
        let report = refresh_for_user_at(&state, 740460, None, day("2026-12-20"), None, false)
            .await
            .expect("fallback rotation refresh");
        assert_eq!(report.unavailable, 5);
    }
    assert!(
        fake.calls().is_empty(),
        "an absent key makes no provider call"
    );

    let connection = crate::db::checkout(&state)
        .await
        .expect("fallback verify connection");
    let row = connection
        .query_one(
            "SELECT count(*), count(checked_at) FROM series_publication_status
             WHERE thread_id BETWEEN 740461 AND 740466",
            &[],
        )
        .await
        .expect("fallback rows");
    assert_eq!(row.get::<_, i64>(0), 6, "every series gets a fallback row");
    assert_eq!(
        row.get::<_, i64>(1),
        6,
        "every fallback write stamps the attempt"
    );
}
