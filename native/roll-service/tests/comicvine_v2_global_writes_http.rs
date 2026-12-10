#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for manual ComicVine mapping writes
//! against the global canonical mapping (#6518).
//!
//! Confirm, replace and remove/unlink all update the shared
//! `global_comicvine_issue_mappings` row with provenance, not only a personal
//! override. A trusted confirmed row owned by another reader is never
//! overwritten by an ordinary user (403), and concurrent confirms serialize to
//! one global row plus durable conflict evidence when the identities disagree.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database).

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::http::StatusCode;
use comicpile_roll_service::AppState;
use comicvine_v2_support::*;
use serde_json::json;
use std::sync::Arc;

async fn extra_user(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    register_user(state, &username).await
}

async fn seed_issue(state: &Arc<AppState>, user_id: i32) -> i32 {
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Saga").await;
    issue(&conn, thread_id, "1", 1).await
}

fn confirm(
    issue_id: i32,
    token: &str,
    csrf: &str,
    comicvine_id: i32,
) -> axum::http::Request<axum::body::Body> {
    call(
        "POST",
        &format!("/api/v2/comicvine/issues/{issue_id}/identity:confirm"),
        token,
        csrf,
        Some(json!({"comicvine_issue_id": comicvine_id})),
    )
}

fn replace(
    issue_id: i32,
    token: &str,
    csrf: &str,
    comicvine_id: i32,
    reason: &str,
) -> axum::http::Request<axum::body::Body> {
    call(
        "POST",
        &format!("/api/v2/comicvine/issues/{issue_id}/identity:replace"),
        token,
        csrf,
        Some(json!({"comicvine_issue_id": comicvine_id, "reason": reason})),
    )
}

#[tokio::test]
async fn confirm_replace_and_remove_write_the_global_mapping_with_provenance() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-global-confirm").await;
    set_key(false);
    let issue_id = seed_issue(&state, user_id).await;
    let conn = state.pool.get().await.unwrap();

    let (status, body) = send(&state, confirm(issue_id, &token, &csrf, 1111)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let row = conn
        .query_one(
            "SELECT g.id, e.external_id, g.edition_key, g.status, g.provenance_source, \
                    g.confidence, g.evidence_json->>'user_id', i.global_issue_mapping_id \
             FROM global_comicvine_issue_mappings g \
             JOIN external_identities e ON e.id = g.external_identity_id \
             JOIN issues i ON i.global_issue_mapping_id = g.id \
             WHERE i.id = $1",
            &[&issue_id],
        )
        .await
        .unwrap();
    let global_id: i32 = row.get(0);
    assert_eq!(row.get::<_, String>(1), "1111");
    assert_eq!(row.get::<_, String>(2), "issue-edition::saga:1");
    assert_eq!(row.get::<_, String>(3), "confirmed");
    assert_eq!(row.get::<_, String>(4), "user_confirmed");
    assert_eq!(row.get::<_, f64>(5), 1.0);
    assert_eq!(row.get::<_, String>(6), user_id.to_string());
    assert_eq!(row.get::<_, i32>(7), global_id);

    // Replace changes the same canonical row (with provenance), never only a
    // personal override.
    let (status, body) = send(
        &state,
        replace(issue_id, &token, &csrf, 2222, "wrong volume"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let row = conn
        .query_one(
            "SELECT g.id, e.external_id, g.edition_key, g.status, g.provenance_source, \
                    g.evidence_json->>'reason', g.evidence_json->>'previous_external_id' \
             FROM global_comicvine_issue_mappings g \
             JOIN external_identities e ON e.id = g.external_identity_id \
             WHERE g.id = $1",
            &[&global_id],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, i32>(0), global_id);
    assert_eq!(row.get::<_, String>(1), "2222");
    assert_eq!(row.get::<_, String>(2), "issue-edition::saga:1");
    assert_eq!(row.get::<_, String>(3), "confirmed");
    assert_eq!(row.get::<_, String>(4), "user_replaced");
    assert_eq!(
        row.get::<_, Option<String>>(5).as_deref(),
        Some("wrong volume")
    );
    assert_eq!(
        row.get::<_, Option<String>>(6).as_deref(),
        Some("1111"),
        "the correction keeps the replaced identity as provenance"
    );
    let global_count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_issue_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(global_count, 1, "replace must not fork a second global row");

    // Remove/unlink marks the shared row unresolved with provenance.
    let (status, body) = send(
        &state,
        call(
            "DELETE",
            &format!("/api/v2/comicvine/issues/{issue_id}/identity"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let row = conn
        .query_one(
            "SELECT g.status, g.provenance_source, g.confidence, g.evidence_json->>'user_id' \
             FROM global_comicvine_issue_mappings g WHERE g.id = $1",
            &[&global_id],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "unresolved");
    assert_eq!(row.get::<_, String>(1), "user_unlinked");
    assert_eq!(row.get::<_, Option<f64>>(2), None);
    assert_eq!(row.get::<_, String>(3), user_id.to_string());
}

#[tokio::test]
async fn ordinary_reader_cannot_overwrite_another_readers_trusted_global_mapping() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("cvv2-global-auth-a").await;
    set_key(false);
    let (token_b, csrf_b, user_b) = extra_user(&state, "cvv2-global-auth-b").await;
    let issue_a = seed_issue(&state, user_a).await;
    let issue_b = seed_issue(&state, user_b).await;
    let conn = state.pool.get().await.unwrap();

    let (status, body) = send(&state, confirm(issue_a, &token_a, &csrf_a, 1111)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // Same canonical edition, different provider identity: the second ordinary
    // reader is refused instead of replacing the trusted mapping.
    let (status, body) = send(&state, confirm(issue_b, &token_b, &csrf_b, 2222)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");

    let row = conn
        .query_one(
            "SELECT e.external_id, g.evidence_json->>'user_id' \
             FROM global_comicvine_issue_mappings g \
             JOIN external_identities e ON e.id = g.external_identity_id \
             WHERE g.edition_key = 'issue-edition::saga:1'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "1111");
    assert_eq!(row.get::<_, String>(1), user_a.to_string());

    let personal_b: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings WHERE issue_id = $1",
            &[&issue_b],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        personal_b, 0,
        "the refused confirm writes no personal override"
    );

    let row = conn
        .query_one(
            "SELECT c.competing_identity_key, c.reason \
             FROM global_comicvine_mapping_conflicts c \
             WHERE c.mapping_kind = 'issue' AND c.edition_key = 'issue-edition::saga:1'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "identity:comicvine:issue:2222");
    assert_eq!(row.get::<_, String>(1), "conflicting_confirmation");

    // Confirming the same canonical identity is allowed: it never overwrites
    // the trusted row, it joins it.
    let (status, body) = send(&state, confirm(issue_b, &token_b, &csrf_b, 1111)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let unchanged: String = conn
        .query_one(
            "SELECT e.external_id FROM global_comicvine_issue_mappings g \
             JOIN external_identities e ON e.id = g.external_identity_id \
             WHERE g.edition_key = 'issue-edition::saga:1'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(unchanged, "1111");
    assert_ne!(user_b, user_a);
}

#[tokio::test]
async fn concurrent_confirms_leave_one_global_row_and_a_conflict_record() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("cvv2-global-race-a").await;
    set_key(false);
    let (token_b, csrf_b, user_b) = extra_user(&state, "cvv2-global-race-b").await;
    let issue_a = seed_issue(&state, user_a).await;
    let issue_b = seed_issue(&state, user_b).await;

    let (result_a, result_b) = tokio::join!(
        send(&state, confirm(issue_a, &token_a, &csrf_a, 1111)),
        send(&state, confirm(issue_b, &token_b, &csrf_b, 2222)),
    );

    let (winner_external, loser_external) = match (result_a.0, result_b.0) {
        (StatusCode::OK, StatusCode::FORBIDDEN) => ("1111", "2222"),
        (StatusCode::FORBIDDEN, StatusCode::OK) => ("2222", "1111"),
        other => panic!("expected one winner and one 403, got {other:?}"),
    };

    let conn = state.pool.get().await.unwrap();
    let rows = conn
        .query(
            "SELECT e.external_id, g.status, g.evidence_json->>'user_id' \
             FROM global_comicvine_issue_mappings g \
             JOIN external_identities e ON e.id = g.external_identity_id \
             WHERE g.edition_key = 'issue-edition::saga:1'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rows.len(),
        1,
        "concurrent confirms converge on one global row"
    );
    assert_eq!(rows[0].get::<_, String>(0), winner_external);
    assert_eq!(rows[0].get::<_, String>(1), "confirmed");

    let conflicts = conn
        .query(
            "SELECT c.competing_identity_key FROM global_comicvine_mapping_conflicts c \
             WHERE c.mapping_kind = 'issue' AND c.edition_key = 'issue-edition::saga:1'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        conflicts.len(),
        1,
        "the losing identity is retained as conflict evidence"
    );
    assert_eq!(
        conflicts[0].get::<_, String>(0),
        format!("identity:comicvine:issue:{loser_external}")
    );
}

#[tokio::test]
async fn admin_may_correct_another_readers_trusted_global_mapping() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("cvv2-global-admin-a").await;
    set_key(false);
    let (token_b, csrf_b, user_b) = extra_user(&state, "cvv2-global-admin-b").await;
    let issue_a = seed_issue(&state, user_a).await;
    let issue_b = seed_issue(&state, user_b).await;
    let conn = state.pool.get().await.unwrap();

    let (status, body) = send(&state, confirm(issue_a, &token_a, &csrf_a, 1111)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // An administrator is the explicit authority that may overwrite another
    // reader's trusted confirmed mapping.
    conn.execute("UPDATE users SET is_admin = true WHERE id = $1", &[&user_b])
        .await
        .unwrap();
    let (status, body) = send(&state, confirm(issue_b, &token_b, &csrf_b, 2222)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let row = conn
        .query_one(
            "SELECT e.external_id, g.provenance_source, g.evidence_json->>'user_id' \
             FROM global_comicvine_issue_mappings g \
             JOIN external_identities e ON e.id = g.external_identity_id \
             WHERE g.edition_key = 'issue-edition::saga:1'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "2222");
    assert_eq!(row.get::<_, String>(1), "user_confirmed");
    assert_eq!(row.get::<_, String>(2), user_b.to_string());
    assert_ne!(user_a, user_b);
}

#[tokio::test]
async fn confirm_updates_the_backfilled_row_using_the_canonical_series_edition() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-global-edition").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Saga").await;
    let issue_id = issue(&conn, thread_id, "1", 1).await;

    // A confirmed global series mapping owns the canonical publisher/volume
    // components the backfill used, even though neither provider identity has
    // hydrated metadata yet.
    let series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, \
                 created_at, updated_at) \
             VALUES ('comicvine', 'series', '4050-9999', \
                     'https://comicvine.gamespot.com/volume/4050-9999/', \
                     '{}'::json, now(), now()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let series_mapping: i32 = conn
        .query_one(
            "INSERT INTO global_comicvine_series_mappings \
                (identity_key, external_identity_id, edition_key, publisher_key, \
                 volume_key, status, provenance_source, confidence, evidence_json, \
                 created_at, updated_at) \
             VALUES ($1, $2, 'series-edition:image:saga::y2012', 'image', \
                     'saga::y2012', 'confirmed', 'backfill', 1.0, '{}'::jsonb, \
                     now(), now()) RETURNING id",
            &[&"identity:comicvine:series:4050-9999", &series_identity],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "UPDATE threads SET global_series_mapping_id = $2 WHERE id = $1",
        &[&thread_id, &series_mapping],
    )
    .await
    .unwrap();
    let issue_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, \
                 created_at, updated_at) \
             VALUES ('comicvine', 'issue', '9999', \
                     'https://comicvine.gamespot.com/issue/4000-9999/', \
                     '{}'::json, now(), now()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let backfilled: i32 = conn
        .query_one(
            "INSERT INTO global_comicvine_issue_mappings \
                (identity_key, external_identity_id, edition_key, series_mapping_id, \
                 publisher_key, volume_key, issue_number_key, status, \
                 provenance_source, confidence, evidence_json, created_at, updated_at) \
             VALUES ($1, $2, 'issue-edition:image:saga::y2012:1', $3, 'image', \
                     'saga::y2012', '1', 'candidate', 'backfill', 0.5, \
                     '{}'::jsonb, now(), now()) RETURNING id",
            &[
                &"identity:comicvine:issue:9999",
                &issue_identity,
                &series_mapping,
            ],
        )
        .await
        .unwrap()
        .get(0);

    let (status, body) = send(&state, confirm(issue_id, &token, &csrf, 9999)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let rows = conn
        .query(
            "SELECT id, edition_key, series_mapping_id, status, provenance_source \
             FROM global_comicvine_issue_mappings",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rows.len(),
        1,
        "confirm must update, not fork, the backfilled row"
    );
    assert_eq!(rows[0].get::<_, i32>(0), backfilled);
    assert_eq!(
        rows[0].get::<_, String>(1),
        "issue-edition:image:saga::y2012:1"
    );
    assert_eq!(rows[0].get::<_, Option<i32>>(2), Some(series_mapping));
    assert_eq!(rows[0].get::<_, String>(3), "confirmed");
    assert_eq!(rows[0].get::<_, String>(4), "user_confirmed");
}

#[tokio::test]
async fn non_owner_unlink_keeps_another_readers_confirmed_global_mapping() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("cvv2-global-unlink-a").await;
    set_key(false);
    let (token_b, csrf_b, user_b) = extra_user(&state, "cvv2-global-unlink-b").await;
    let issue_a = seed_issue(&state, user_a).await;
    let issue_b = seed_issue(&state, user_b).await;
    let conn = state.pool.get().await.unwrap();

    let (status, body) = send(&state, confirm(issue_a, &token_a, &csrf_a, 1111)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    // Joining the same canonical identity is allowed.
    let (status, body) = send(&state, confirm(issue_b, &token_b, &csrf_b, 1111)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // A plain reader may unlink their own personal mapping, but that never
    // destroys the other reader's shared row.
    let (status, body) = send(
        &state,
        call(
            "DELETE",
            &format!("/api/v2/comicvine/issues/{issue_b}/identity"),
            &token_b,
            &csrf_b,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["has_confirmed_identity"], false);
    let row = conn
        .query_one(
            "SELECT g.status, g.evidence_json->>'user_id' \
             FROM global_comicvine_issue_mappings g \
             WHERE g.edition_key = 'issue-edition::saga:1'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "confirmed");
    assert_eq!(row.get::<_, String>(1), user_a.to_string());
    let pointer: Option<i32> = conn
        .query_one(
            "SELECT global_issue_mapping_id FROM issues WHERE id = $1",
            &[&issue_b],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        pointer, None,
        "the personal issue drops its canonical claim"
    );
    assert_ne!(user_a, user_b);
}
