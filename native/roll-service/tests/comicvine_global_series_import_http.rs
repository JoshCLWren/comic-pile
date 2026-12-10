#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for consuming global ComicVine series
//! mappings during import (#6518).
//!
//! The backfill (#6517) populates `global_comicvine_series_mappings` and sets
//! `threads.global_series_mapping_id` to the winning global edition. When a
//! reader imports a series they never personally mapped, the import consults
//! the global canonical mapping and joins the canonical thread instead of
//! creating a duplicate.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database).

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::{
    http::{HeaderMap, StatusCode},
};
use bytes::Bytes;
use comicpile_roll_service::AppState;
use comicvine_v2_support::*;
use serde_json::{json, Value};
use std::sync::Arc;

fn fake(state: &Arc<AppState>) -> &comicpile_roll_service::outbound::RecordingFakeOutbound {
    state
        .outbound
        .as_any()
        .downcast_ref::<comicpile_roll_service::outbound::RecordingFakeOutbound>()
        .expect("test state uses the recording fake outbound client")
}

/// Queue one canned ComicVine envelope (`status_code: 1`) for the next call.
fn provider_ok(state: &Arc<AppState>, mut payload: Value) {
    payload["status_code"] = json!(1);
    payload["error"] = json!("OK");
    fake(state).push_ok(
        http::StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(payload.to_string()),
    );
}

fn roster_row(id: i64, number: &str, volume: i64) -> Value {
    json!({"id": id, "issue_number": number, "name": format!("Issue {number}"),
           "site_detail_url": format!("https://comicvine.gamespot.com/issue/4000-{id}/"),
           "volume": {"id": volume, "name": "Volume"}})
}

/// A canned ComicVine volume response whose publisher/name/start_year derive
/// to edition key `series-edition:dc:batman::y1940`.
fn batman_volume() -> Value {
    json!({"results": {"id": 4242, "name": "Batman", "publisher": "DC", "start_year": 1940}})
}

/// A caned roster of three issues for volume 4242.
fn batman_roster() -> Value {
    json!({"number_of_total_results": 3, "results": [
        roster_row(1001, "1", 4242), roster_row(1002, "2", 4242), roster_row(1003, "3", 4242)]})
}

/// Insert a confirmed global ComicVine series mapping for the DC Batman (1940)
/// edition and return its id.
async fn insert_global_series_mapping(conn: &Conn) -> i32 {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', '4242', \
                     'https://comicvine.gamespot.com/volume/4050-4242/', \
                     '{}'::json, NOW(), NOW()) \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.query_one(
        "INSERT INTO global_comicvine_series_mappings \
            (identity_key, external_identity_id, edition_key, publisher_key, volume_key, \
             status, provenance_source, confidence, evidence_json, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, 'confirmed', 'backfill', 1.0, '{}'::jsonb, NOW(), NOW()) \
         RETURNING id",
        &[
            &"identity:comicvine:series:4242".to_string(),
            &identity,
            &"series-edition:dc:batman::y1940".to_string(),
            &"dc".to_string(),
            &"batman::y1940".to_string(),
        ],
    )
    .await
    .unwrap()
    .get(0)
}

/// A reader who owns a thread whose global_series_mapping_id points at a
/// confirmed global mapping joins that canonical thread on import instead of
/// creating a duplicate, even though they have no personal series mapping.
#[tokio::test]
async fn import_series_joins_canonical_global_series_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-global-join").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();

    // The reader owns a thread titled "Batman" with no personal series mapping.
    let thread_id = thread(&conn, user_id, "Batman").await;
    issue(&conn, thread_id, "1", 1).await;
    issue(&conn, thread_id, "2", 2).await;

    // The backfill assigned this thread to the canonical global edition.
    let mapping_id = insert_global_series_mapping(&conn).await;
    conn.execute(
        "UPDATE threads SET global_series_mapping_id = $1 WHERE id = $2",
        &[&mapping_id, &thread_id],
    )
    .await
    .unwrap();

    provider_ok(&state, batman_volume());
    provider_ok(&state, batman_roster());
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 4242})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_created"], false, "{body:?}");
    assert_eq!(body["thread_id"], thread_id as i64, "{body:?}");
    assert_eq!(body["series_name"], "Batman");
    assert_eq!(body["total_issues_in_series"], 3);
    assert_eq!(body["issues_adopted"], 1);
    assert_eq!(body["issues_skipped"], 2);

    // No second thread was created.
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1, "the import must not create a second series");
}

/// When the reader has a personal confirmed series mapping, it takes
/// precedence over the global mapping even when the global mapping points at a
/// different thread. Both mappings can share the same provider identity row.
#[tokio::test]
async fn import_series_personal_mapping_beats_global_mapping() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-global-personal").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();

    // Shared provider identity for volume 4242.
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', '4242', '{}'::json, NOW(), NOW()) \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    // Reader's own thread with a personal confirmed series mapping.
    let personal_thread = thread(&conn, user_id, "My Batman").await;
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, confidence, \
             created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'comicvine_series_import', 1.0, NOW(), NOW())",
        &[&personal_thread, &identity],
    )
    .await
    .unwrap();

    // Separate canonical global mapping pointing at a different thread.
    let other_thread = thread(&conn, user_id, "Canonical Batman").await;
    issue(&conn, other_thread, "1", 1).await;
    let mapping_id: i32 = conn
        .query_one(
            "INSERT INTO global_comicvine_series_mappings \
                (identity_key, external_identity_id, edition_key, publisher_key, volume_key, \
                 status, provenance_source, confidence, evidence_json, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, 'confirmed', 'backfill', 1.0, '{}'::jsonb, NOW(), NOW()) \
             RETURNING id",
            &[
                &"identity:comicvine:series:4242".to_string(),
                &identity,
                &"series-edition:dc:batman::y1940".to_string(),
                &"dc".to_string(),
                &"batman::y1940".to_string(),
            ],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "UPDATE threads SET global_series_mapping_id = $1 WHERE id = $2",
        &[&mapping_id, &other_thread],
    )
    .await
    .unwrap();

    provider_ok(&state, batman_volume());
    provider_ok(&state, batman_roster());
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 4242})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_created"], false, "{body:?}");
    assert_eq!(body["thread_id"], personal_thread as i64, "{body:?}");
}

/// Without any global mapping, the import creates a new thread (existing
/// behavior unchanged).
#[tokio::test]
async fn import_series_without_global_mapping_creates_new_thread() {
    let (state, token, csrf, _user_id, _guard) = setup_user("cvv2-global-none").await;
    set_key(true);
    let _conn = state.pool.get().await.unwrap();

    provider_ok(&state, batman_volume());
    provider_ok(&state, batman_roster());
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 4242})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_created"], true, "{body:?}");
    assert_eq!(body["series_name"], "Batman");
}

/// The edition key derivation matters: a volume whose publisher/name/year do
/// not match the global mapping's edition key is not joined through it.
#[tokio::test]
async fn import_series_non_matching_edition_ignores_global_mapping() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-global-nomatch").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();

    // Reader owns a thread mapped to a *different* edition key.
    let thread_id = thread(&conn, user_id, "Batman").await;
    let mapping_id = insert_global_series_mapping(&conn).await; // dc:batman::y1940
    conn.execute(
        "UPDATE threads SET global_series_mapping_id = $1 WHERE id = $2",
        &[&mapping_id, &thread_id],
    )
    .await
    .unwrap();

    // Import a Marvel Batman volume: edition key differs, so no global join.
    provider_ok(
        &state,
        json!({"results": {"id": 4242, "name": "Batman", "publisher": "Marvel", "start_year": 1940}}),
    );
    provider_ok(&state, batman_roster());
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 4242})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_created"], true, "{body:?}");
    // A new thread was created; the original thread is untouched.
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 2);
}

/// The `comicvine_global_identity` Rust derivation matches the edition key
/// stored by the backfill, so imports resolve the same canonical identity.
#[test]
fn rust_series_edition_key_matches_backfill_edition_key() {
    use comicpile_roll_service::comicvine_global_identity as gi;
    let key = gi::series_edition_key(Some("DC"), "Batman", Some(1940))
        .expect("DC Batman 1940 is an identifiable series edition");
    assert_eq!(key, "series-edition:dc:batman::y1940");
}
