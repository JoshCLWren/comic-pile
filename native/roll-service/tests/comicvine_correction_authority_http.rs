#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for ComicVine correction authority and
//! import reuse (#6518). Requires `RUST_ROLL_TEST_DATABASE_URL`.

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::http::StatusCode;
use comicpile_roll_service::outbound::RecordingFakeOutbound;
use comicpile_roll_service::AppState;
use comicvine_v2_support::*;
use serde_json::json;
use std::sync::Arc;

fn fake(state: &Arc<AppState>) -> &RecordingFakeOutbound {
    state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state uses the recording fake outbound client")
}

async fn grant_id(state: &Arc<AppState>, old_id: i32, id: i32) {
    let connection = state.pool.get().await.unwrap();
    connection
        .execute(
            "UPDATE users SET id = $2, is_admin = true, can_edit_comicvine = true WHERE id = $1",
            &[&old_id, &id],
        )
        .await
        .unwrap();
}

async fn issue_mapping_counters(conn: &Conn) -> (i64, i64) {
    let row = conn
        .query_one(
            "SELECT (SELECT count(*) FROM issue_external_identity_mappings), \
                    (SELECT count(*) FROM global_comicvine_issue_mappings)",
            &[],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1))
}

#[tokio::test]
async fn ordinary_reader_cannot_confirm_replace_or_remove_an_identity() {
    let (state, _token, _csrf, _admin_id, _guard) = setup_user("cvcorr-ordinary-admin").await;
    set_key(false);
    let (token, csrf, reader_id) = add_user(&state, "cvcorr-ordinary", false, false).await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, reader_id, "Saga").await;
    let issue_id = issue(&conn, thread_id, "1", 1).await;
    let base = format!("/api/v2/comicvine/issues/{issue_id}");

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 1111})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    assert_eq!(body["detail"], "ComicVine edit permission required");

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:replace"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 2222})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");

    let (status, body) = send(
        &state,
        call("DELETE", &format!("{base}/identity"), &token, &csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    assert_eq!(issue_mapping_counters(&conn).await, (0, 0));
}

#[tokio::test]
async fn admin_confirm_persists_global_provenance_and_import_reuses_it_without_provider() {
    let (state, token, csrf, admin_id, _guard) = setup_user("cvcorr-admin-reuse").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, admin_id, "Saga").await;
    let issue_id = issue(&conn, thread_id, "1", 1).await;
    let base = format!("/api/v2/comicvine/issues/{issue_id}");

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 5555})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let row = conn
        .query_one(
            "SELECT g.id, g.status, g.decided_by_user_id, i.global_issue_mapping_id, m.status \
             FROM global_comicvine_issue_mappings g \
             JOIN issues i ON i.id = $1 \
             JOIN issue_external_identity_mappings m ON m.issue_id = i.id \
               AND m.external_identity_id = g.external_identity_id \
             WHERE g.identity_key = 'identity:comicvine:issue:5555'",
            &[&issue_id],
        )
        .await
        .unwrap();
    let mapping_id: i32 = row.get(0);
    assert_eq!(row.get::<_, String>(1), "confirmed");
    assert_eq!(row.get::<_, Option<i32>>(2), Some(admin_id));
    assert_eq!(row.get::<_, Option<i32>>(3), Some(mapping_id));
    assert_eq!(row.get::<_, String>(4), "confirmed");

    let (reader_token, reader_csrf, reader_id) =
        add_user(&state, "cvcorr-reuse-reader", false, false).await;
    set_key(true);
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &reader_token,
            &reader_csrf,
            Some(json!({"title": "Saga", "comicvine_issue_id": 5555, "issue_number": "1"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert!(
        body.get("metadata_hydration").is_none(),
        "reused global identity must not fetch provider metadata: {body:?}"
    );
    assert!(
        fake(&state).calls().is_empty(),
        "reimport of a confirmed global identity must make zero provider calls"
    );
    let reader_issue_id = body["issue_id"].as_i64().unwrap() as i32;
    let reader_pointer: Option<i32> = conn
        .query_one(
            "SELECT i.global_issue_mapping_id FROM issues i \
             JOIN threads t ON t.id = i.thread_id \
             WHERE i.id = $1 AND t.user_id = $2",
            &[&reader_issue_id, &reader_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(reader_pointer, Some(mapping_id));
    let decided_by: Option<i32> = conn
        .query_one(
            "SELECT decided_by_user_id FROM global_comicvine_issue_mappings WHERE id = $1",
            &[&mapping_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(decided_by, Some(admin_id));
}

#[tokio::test]
async fn lower_authority_editor_cannot_override_and_lower_numeric_id_wins() {
    let (state, token, csrf, first_id, _guard) = setup_user("cvcorr-rank-base").await;
    set_key(false);
    grant_id(&state, first_id, 1).await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, 1, "User One Saga").await;
    let issue_id = issue(&conn, thread_id, "1", 1).await;
    let base = format!("/api/v2/comicvine/issues/{issue_id}");
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 7777})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let (high_token, high_csrf, high_id) =
        add_user_with_id(&state, 920002, "cvcorr-high", true, true).await;
    let high_thread = thread(&conn, high_id, "High Saga").await;
    let high_issue = issue(&conn, high_thread, "1", 1).await;
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{high_issue}/identity:confirm"),
            &high_token,
            &high_csrf,
            Some(json!({"comicvine_issue_id": 7777})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");

    // A fresh identity can be created by any authorized editor. A higher id
    // cannot revise it; a lower id can; user 1 always wins.
    let (mid_token, mid_csrf, mid_id) =
        add_user_with_id(&state, 920001, "cvcorr-mid", true, true).await;
    let mid_thread = thread(&conn, mid_id, "Mid Saga").await;
    let mid_issue = issue(&conn, mid_thread, "1", 1).await;
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{mid_issue}/identity:confirm"),
            &mid_token,
            &mid_csrf,
            Some(json!({"comicvine_issue_id": 8888})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{high_issue}/identity:replace"),
            &high_token,
            &high_csrf,
            Some(json!({"comicvine_issue_id": 8888})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");

    let (low_token, low_csrf, low_id) =
        add_user_with_id(&state, 919999, "cvcorr-low", true, true).await;
    let low_thread = thread(&conn, low_id, "Low Saga").await;
    let low_issue = issue(&conn, low_thread, "1", 1).await;
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{low_issue}/identity:confirm"),
            &low_token,
            &low_csrf,
            Some(json!({"comicvine_issue_id": 8888})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let decided_by: Option<i32> = conn
        .query_one(
            "SELECT decided_by_user_id FROM global_comicvine_issue_mappings \
             WHERE identity_key = 'identity:comicvine:issue:8888'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(decided_by, Some(low_id));

    let high_issue_id = high_issue;
    let identity_id: i32 = conn
        .query_one(
            "SELECT id FROM external_identities WHERE provider = 'comicvine' \
             AND entity_type = 'issue' AND external_id = '8888'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
            (issue_id, external_identity_id, status, evidence_source, evidence_json, \
             confidence, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'test', '{}'::json, 1.0, NOW(), NOW())",
        &[&high_issue_id, &identity_id],
    )
    .await
    .unwrap();
    let (status, body) = send(
        &state,
        call(
            "DELETE",
            &format!("/api/v2/comicvine/issues/{high_issue_id}/identity"),
            &high_token,
            &high_csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    let _ = mid_id;
}

#[tokio::test]
async fn unlink_preserves_provenance_and_ordinary_reimport_does_not_restore_it() {
    let (state, token, csrf, admin_id, _guard) = setup_user("cvcorr-unlink-admin").await;
    set_key(false);
    grant_id(&state, admin_id, 1).await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, 1, "Unlink Saga").await;
    let issue_id = issue(&conn, thread_id, "1", 1).await;
    let base = format!("/api/v2/comicvine/issues/{issue_id}");
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 6666})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, body) = send(
        &state,
        call("DELETE", &format!("{base}/identity"), &token, &csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let row = conn
        .query_one(
            "SELECT status, decided_by_user_id FROM global_comicvine_issue_mappings \
             WHERE identity_key = 'identity:comicvine:issue:6666'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "unresolved");
    assert_eq!(row.get::<_, Option<i32>>(1), Some(1));
    let pointer: Option<i32> = conn
        .query_one(
            "SELECT global_issue_mapping_id FROM issues WHERE id = $1",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(pointer, None);

    let (reader_token, reader_csrf, reader_id) =
        add_user(&state, "cvcorr-unlink-reader", false, false).await;
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &reader_token,
            &reader_csrf,
            Some(json!({"title": "Unlink Saga", "comicvine_issue_id": 6666, "issue_number": "1"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let reader_issue_id = body["issue_id"].as_i64().unwrap() as i32;
    let row = conn
        .query_one(
            "SELECT g.status, g.decided_by_user_id, i.global_issue_mapping_id \
             FROM global_comicvine_issue_mappings g \
             JOIN issues i ON i.id = $1 \
             WHERE g.identity_key = 'identity:comicvine:issue:6666'",
            &[&reader_issue_id],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "unresolved");
    assert_eq!(row.get::<_, Option<i32>>(1), Some(1));
    assert_eq!(row.get::<_, Option<i32>>(2), None);

    let (high_token, high_csrf, high_id) =
        add_user_with_id(&state, 920009, "cvcorr-unlink-high", true, true).await;
    let high_thread = thread(&conn, high_id, "High Unlink Saga").await;
    let high_issue = issue(&conn, high_thread, "1", 1).await;
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{high_issue}/identity:confirm"),
            &high_token,
            &high_csrf,
            Some(json!({"comicvine_issue_id": 6666})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    let _ = reader_id;
}

#[tokio::test]
async fn disabled_admin_cannot_confirm_replace_or_unlink_an_identity() {
    let (state, _token, _csrf, _admin_id, _guard) = setup_user("cvcorr-disabled-admin-base").await;
    set_key(false);
    let (token, csrf, disabled_admin_id) =
        add_user(&state, "cvcorr-disabled-admin", true, false).await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, disabled_admin_id, "Disabled Admin Saga").await;
    let issue_id = issue(&conn, thread_id, "1", 1).await;
    let base = format!("/api/v2/comicvine/issues/{issue_id}");

    // A disabled admin (is_admin without can_edit_comicvine) has no
    // ComicVine edit authority: every authoritative write is refused with 403.
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 1111})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    assert_eq!(body["detail"], "ComicVine edit permission required");

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:replace"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 2222})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");

    let (status, body) = send(
        &state,
        call("DELETE", &format!("{base}/identity"), &token, &csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    assert_eq!(issue_mapping_counters(&conn).await, (0, 0));
}
