#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for the #6491 duplicate-series
//! conflicts on `POST /api/v2/comicvine/issues:import`.
//!
//! CBL Add must name the existing thread/issue and answer a structured 409
//! instead of silently creating a duplicate series thread. Two paths are
//! covered: a same-titled owned thread with no confirmed volume mapping, and
//! an ambiguous volume mapping where one owned thread already has the issue
//! number. Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local
//! database).
//!

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::http::StatusCode;
use comicvine_v2_support::*;
use serde_json::json;

/// Confirm one ComicVine series identity on an owned thread.
async fn series_mapping(conn: &Conn, thread_id: i32, volume: &str) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', $1, '{}'::json, NOW(), NOW()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET updated_at = NOW() RETURNING id",
            &[&volume],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, confidence, \
             created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'comicvine_series_import', 1.0, NOW(), NOW())",
        &[&thread_id, &identity],
    )
    .await
    .unwrap();
}

/// Without a confirmed volume mapping, importing an issue number that already
/// exists in a same-titled thread is a structured 409 naming that thread and
/// issue instead of silently creating a duplicate series thread.
#[tokio::test]
async fn import_issue_same_titled_thread_with_occupied_number_conflicts() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-titleconflict").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let existing_thread = thread(&conn, user_id, "CBL: Gambit (1999)").await;
    let existing_issue = issue(&conn, existing_thread, "5", 1).await;

    let path = "/api/v2/comicvine/issues:import";
    let (status, body) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({
                "title": "Gambit (1999)", "comicvine_issue_id": 66893, "issue_number": "5"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    let detail = &body["detail"];
    assert_eq!(detail["code"], "issue_number_conflict");
    assert_eq!(detail["thread_id"], existing_thread);
    assert_eq!(detail["thread_title"], "CBL: Gambit (1999)");
    assert_eq!(detail["issue_number"], "5");
    assert_eq!(detail["existing_issue_id"], existing_issue);

    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1, "the conflict must not duplicate the series");
}

/// #7202: a fresh single-issue import never stores the legacy `CBL:` marker,
/// even when the caller supplies it; the bare series title is stored instead.
#[tokio::test]
async fn import_issue_never_stores_an_import_marker_in_the_title() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-baretitle").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();

    let path = "/api/v2/comicvine/issues:import";
    let (status, body) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({
                "title": "CBL: Gambit (1999)", "comicvine_issue_id": 66893, "issue_number": "5"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let thread_id = body["thread_id"].as_i64().unwrap() as i32;
    let stored: String = conn
        .query_one("SELECT title FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        stored, "Gambit (1999)",
        "no import marker in a stored title"
    );
    let owners: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1 AND id = $2",
            &[&user_id, &thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(owners, 1);
}

/// Several owned threads claim one volume and one already owns the issue
/// number. The import names that exact thread and conflicts instead of
/// creating yet another duplicate.
#[tokio::test]
async fn import_issue_ambiguous_volume_mapping_with_occupied_number_conflicts() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-ambigconflict").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let left = thread(&conn, user_id, "Left").await;
    let right = thread(&conn, user_id, "Right").await;
    let existing = issue(&conn, right, "3", 1).await;
    series_mapping(&conn, left, "7100").await;
    series_mapping(&conn, right, "7100").await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Ambiguous Conflict", "comicvine_issue_id": 7302,
                "issue_number": "3", "comicvine_volume_id": "4050-7100"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(body["detail"]["code"], "issue_number_conflict");
    assert_eq!(body["detail"]["thread_id"], right);
    assert_eq!(body["detail"]["thread_title"], "Right");
    assert_eq!(body["detail"]["existing_issue_id"], existing);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 2, "the conflict must not create a third thread");
}
