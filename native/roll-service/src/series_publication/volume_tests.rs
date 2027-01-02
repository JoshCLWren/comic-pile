//! Volume-level scheduling and verified-row policy for the publication refresh.

use super::*;
use crate::{config::Config, outbound::RecordingFakeOutbound, test_support::DB_LOCK};
use axum::http::{HeaderMap, StatusCode};
use bytes::Bytes;
use serde_json::{json, Value};

fn day(raw: &str) -> NaiveDate {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").expect("fixture day")
}

async fn fixture(fake: &Arc<RecordingFakeOutbound>) -> Arc<AppState> {
    let database = crate::test_support::database_url().await;
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(database.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-series-publication-test".into()),
        _ => None,
    })
    .expect("publication test config");
    let state =
        Arc::new(AppState::with_outbound(config, fake.clone()).expect("publication test state"));
    crate::test_support::reset(&state).await;
    state
}

async fn sql(state: &Arc<AppState>, statements: &str) {
    let connection = crate::db::checkout(state).await.expect("seed connection");
    connection
        .batch_execute(statements)
        .await
        .expect("publication fixture statements");
}

/// One thread of `user_id` with a confirmed series identity. The thread id is
/// also the identity id.
async fn track(state: &Arc<AppState>, user_id: i32, thread_id: i32, external_id: &str) {
    sql(
        state,
        &format!(
            "INSERT INTO users (id, username) VALUES ({user_id}, 'reader-{user_id}')
               ON CONFLICT (id) DO NOTHING;
             INSERT INTO threads
               (id, user_id, title, issues_remaining, queue_position, status,
                total_issues, reading_progress)
             VALUES ({thread_id}, {user_id}, 'Volume', 0, {thread_id}, 'active', 0, 'in_progress');
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ({thread_id}, 'comicvine', 'series', '{external_id}', '{{}}'::json,
                     NOW(), NOW())
               ON CONFLICT DO NOTHING;
             INSERT INTO thread_external_series_mappings
               (thread_id, external_identity_id, status, created_at, updated_at)
             VALUES ({thread_id}, {thread_id}, 'confirmed', NOW(), NOW());"
        ),
    )
    .await;
}

async fn release(state: &Arc<AppState>, id: i32, volume: i32, number: &str, store_date: &str) {
    sql(
        state,
        &format!(
            "INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ({id}, 'comicvine', 'issue', '4000-{id}',
                     '{{\"volume_id\":{volume},\"issue_number\":\"{number}\",\"store_date\":\"{store_date}\"}}'::json,
                     NOW(), NOW());"
        ),
    )
    .await;
}

/// `(match_state, fallback_activity, fallback_source, fallback date)`.
async fn stored(state: &Arc<AppState>, thread_id: i32) -> (String, String, String, String) {
    let connection = crate::db::checkout(state).await.expect("verify connection");
    let row = connection
        .query_one(
            "SELECT match_state, fallback_activity, fallback_source,
                    COALESCE(to_char(fallback_newest_store_date, 'YYYY-MM-DD'), '')
             FROM series_publication_status WHERE thread_id = $1",
            &[&thread_id],
        )
        .await
        .expect("stored publication row");
    (row.get(0), row.get(1), row.get(2), row.get(3))
}

fn push(fake: &RecordingFakeOutbound, body: Value) {
    fake.push_ok(
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(body.to_string()),
    );
}

#[tokio::test]
async fn one_volume_across_threads_and_readers_takes_one_lookup() {
    let _guard = DB_LOCK.lock().await;
    let fake = Arc::new(RecordingFakeOutbound::new());
    let state = fixture(&fake).await;
    track(&state, 740470, 740471, "4050-160294").await;
    sql(
        &state,
        "INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status,
            total_issues, reading_progress)
         VALUES (740472, 740470, 'Same volume', 0, 2, 'active', 0, 'in_progress');
         INSERT INTO thread_external_series_mappings
           (thread_id, external_identity_id, status, created_at, updated_at)
         VALUES (740472, 740471, 'confirmed', NOW(), NOW());",
    )
    .await;
    // A second reader with another spelling of the same ComicVine volume.
    track(&state, 740480, 740481, "160294").await;
    release(&state, 740490, 160294, "1", "2026-12-09").await;
    push(&fake, json!({"results": [{"id": 77, "cv_id": 160294}]}));
    push(&fake, json!({"id": 77, "status": "Ongoing", "modified": "2026-12-01T00:00:00Z"}));
    push(&fake, json!({"results": [{"number": "2", "store_date": "2027-01-13"}]}));

    let report = refresh_all_at(&state, Some("TESTKEY"), day("2026-12-20"))
        .await
        .expect("scheduled refresh");

    assert_eq!((report.checked, report.matched), (1, 1));
    assert_eq!(fake.calls().len(), 3);
    for thread_id in [740471, 740472, 740481] {
        let row = stored(&state, thread_id).await;
        assert_eq!(row.0, "matched", "thread {thread_id}");
        assert_eq!(row.3, "2026-12-09", "thread {thread_id}");
    }
}

#[tokio::test]
async fn the_batch_budget_counts_volumes_not_mappings() {
    let _guard = DB_LOCK.lock().await;
    let fake = Arc::new(RecordingFakeOutbound::new());
    let state = fixture(&fake).await;
    for offset in 0..6 {
        let volume = format!("4050-{}", 500 + offset);
        track(&state, 740500, 740501 + offset, &volume).await;
        track(&state, 740510, 740511 + offset, &format!("{}", 500 + offset)).await;
    }

    let report = refresh_all_at(&state, None, day("2026-12-20"))
        .await
        .expect("scheduled refresh");

    assert_eq!(report.unavailable, 5);
    let connection = crate::db::checkout(&state).await.expect("verify connection");
    let row = connection
        .query_one("SELECT count(*) FROM series_publication_status", &[])
        .await
        .expect("row count");
    assert_eq!(row.get::<_, i64>(0), 10, "both readers of five volumes");
}

#[tokio::test]
async fn waiting_no_matches_do_not_starve_other_volumes() {
    let _guard = DB_LOCK.lock().await;
    let fake = Arc::new(RecordingFakeOutbound::new());
    let state = fixture(&fake).await;
    for offset in 0..6 {
        track(&state, 740520, 740521 + offset, &format!("4050-{}", 600 + offset)).await;
    }
    for offset in 0..5 {
        let id = 740521 + offset;
        sql(
            &state,
            &format!(
                "INSERT INTO series_publication_status
                   (thread_id, external_identity_id, match_state, checked_at)
                 VALUES ({id}, {id}, 'none', NOW() - INTERVAL '1 day');"
            ),
        )
        .await;
    }
    push(&fake, json!({"count": 0, "results": []}));

    let report = refresh_all_at(&state, Some("TESTKEY"), day("2026-12-20"))
        .await
        .expect("scheduled refresh");

    assert_eq!((report.missing, report.skipped), (1, 4));
    assert!(fake.calls()[0].path.contains("cv_id=605"));
}

#[tokio::test]
async fn verified_active_ages_out_and_verified_inactive_needs_newer_evidence() {
    let _guard = DB_LOCK.lock().await;
    let fake = Arc::new(RecordingFakeOutbound::new());
    let state = fixture(&fake).await;
    // (thread, source, activity, verified date)
    let rows = [
        (740531, "publisher_verified", "active", "'2024-06-01'"),
        (740532, "publisher_verified", "active", "'2026-06-01'"),
        (740533, "owner_confirmed", "inactive", "'2026-11-01'"),
        (740534, "publisher_verified", "inactive", "'2026-06-01'"),
        (740535, "publisher_verified", "inactive", "NULL"),
    ];
    for (id, source, activity, date) in rows {
        track(&state, 740530, id, &format!("4050-{id}")).await;
        sql(
            &state,
            &format!(
                "INSERT INTO series_publication_status
                   (thread_id, external_identity_id, match_state, fallback_activity,
                    fallback_source, fallback_newest_store_date)
                 VALUES ({id}, {id}, 'unavailable', '{activity}', '{source}', {date});"
            ),
        )
        .await;
    }
    // Older than the verified date for 740533, newer for 740534 and 740535.
    release(&state, 740541, 740533, "1", "2026-10-01").await;
    release(&state, 740542, 740534, "1", "2026-12-09").await;
    release(&state, 740543, 740535, "1", "2026-12-09").await;

    refresh_for_user_at(&state, 740530, None, day("2026-12-20"), None, true)
        .await
        .expect("manual refresh");

    let expected = [
        (740531, "inactive", "publisher_verified", "2024-06-01"),
        (740532, "active", "publisher_verified", "2026-06-01"),
        (740533, "inactive", "owner_confirmed", "2026-11-01"),
        (740534, "active", "comicvine_release_gap", "2026-12-09"),
        (740535, "active", "comicvine_release_gap", "2026-12-09"),
    ];
    for (id, activity, source, date) in expected {
        let row = stored(&state, id).await;
        assert_eq!(
            (row.1.as_str(), row.2.as_str(), row.3.as_str()),
            (activity, source, date),
            "thread {id}"
        );
    }
}

#[tokio::test]
async fn a_reprint_keeps_the_original_release_day() {
    let _guard = DB_LOCK.lock().await;
    let fake = Arc::new(RecordingFakeOutbound::new());
    let state = fixture(&fake).await;
    track(&state, 740550, 740551, "4050-700").await;
    release(&state, 740552, 700, "1", "2026-11-04").await;
    release(&state, 740553, 700, "01", "2026-12-16").await;

    refresh_for_user_at(&state, 740550, None, day("2026-12-20"), None, true)
        .await
        .expect("manual refresh");

    assert_eq!(stored(&state, 740551).await.3, "2026-11-04");
}
