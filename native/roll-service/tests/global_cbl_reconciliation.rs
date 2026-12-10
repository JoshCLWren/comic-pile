#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6293: global CBL reconciliation report (DB-backed).
//!
//! Proves a clean rollout reports no differences, a deliberately altered sequence
//! or personal-state row is detected and attributed to the right identity and
//! reader, and an unrelated reader cannot retrieve another reader's personal report.

#[allow(dead_code)]
mod global_cbl_common;

use axum::{body::Body, http::Request, http::StatusCode};
use comicpile_roll_service::{config::Config, test_support, AppState};
use global_cbl_common::*;
use serde_json::{json, Value};
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn seed_migration_snapshot(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        r#"
        INSERT INTO global_cbl_migration_snapshots
          (custom_cbl_list_id, user_id, definition_key, snapshot_json, created_at)
        VALUES (
          9501, $1, 'source_list:9201:deadbeef',
          $2,
          '2026-01-01 10:00:00+00'
        )
        ON CONFLICT (custom_cbl_list_id) DO NOTHING
        "#,
        &[
            &1_i32,
            &json!({
                "custom_cbl_list_id": 9501,
                "user_id": 1,
                "name": "Shared Source Event",
                "description": "source backed",
                "mode": "loose",
                "source_cbl_source_list_id": 9201,
                "source_revision_sha": "rev-global",
                "source_content_hash": "hash-global",
                "entries": [
                    {"position": 0, "issue_id": 7101, "is_checkpoint": false, "checkpoint_target_issue_ids": [], "gate": "none"},
                    {"position": 1, "issue_id": 7102, "is_checkpoint": true, "checkpoint_target_issue_ids": [7101], "gate": "after_previous"},
                    {"position": 2, "issue_id": 7103, "is_checkpoint": false, "checkpoint_target_issue_ids": [], "gate": "none"}
                ]
            }),
        ],
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn clean_rollout_reports_no_differences_and_other_reader_cannot_see_personal_report() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "recon-authority").await;
    let reader_b = register(&state, "recon-reader-b").await;
    let reader_c = register(&state, "recon-reader-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;
    seed_migration_snapshot(&state).await;

    // Reader B adopts the definition.
    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let adoption_id = adopted["adoption_id"].as_i64().unwrap() as i32;
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;

    // Initial report has no personal snapshot yet (no rollout snapshot captured for this adoption).
    let (status, before) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/reconciliation"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{before}");
    assert_eq!(before["identity_sequence_changed"], false);
    assert_eq!(before["personal_state"]["has_snapshot"], false);
    assert_eq!(before["personal_state"]["difference_count"], 0);

    // Capture a clean rollout snapshot for reader B matching current live state.
    let live_entries = before["personal_state"]["deltas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["live"].clone())
        .collect::<Vec<_>>();
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        r#"
        INSERT INTO global_cbl_personal_state_snapshots
          (definition_id, adoption_id, user_id, custom_cbl_list_id, definition_key, definition_identity_sequence, personal_state_json, captured_at)
        VALUES ($1,$2,$3,$4,$5,$6,$7,'2026-01-01 10:00:00+00')
        "#,
        &[
            &SOURCE_DEF,
            &adoption_id,
            &reader_b.id,
            &b_list_id,
            &"source_list:9201:deadbeef".to_string(),
            &before["live_ordered_identity_sequence"],
            &Value::Array(live_entries.clone()),
        ],
    )
    .await
    .unwrap();

    let (status, clean) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/reconciliation"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{clean}");
    assert_eq!(clean["identity_sequence_changed"], false);
    assert_eq!(clean["personal_state"]["has_snapshot"], true);
    assert_eq!(clean["personal_state"]["difference_count"], 0);
    assert!(clean["conflicts"].as_array().unwrap().is_empty());
    assert_eq!(clean["adoption_count"].as_i64().unwrap(), 2); // authority + reader_b

    // An authored definition has no migration baseline, so it is not flagged as
    // an identity-level change; the empty migrated sequence stays visible.
    let (status, authored) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{CUSTOM_DEF}/reconciliation"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{authored}");
    assert_eq!(authored["identity_sequence_changed"], false);
    assert!(authored["migrated_ordered_identity_sequence"]
        .as_array()
        .unwrap()
        .is_empty());

    // Unrelated reader C cannot retrieve reader B's personal report.
    let (status, c_report) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/reconciliation"),
        &reader_c,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{c_report}");
    // C has no snapshot/adoption personal baseline of their own.
    assert_eq!(c_report["personal_state"]["has_snapshot"], false);
    // C must not see B's snapshot id.
    assert!(c_report["personal_state"]["snapshot_id"].is_null());
    // No delta should reference B's user-specific mapped issue IDs as snapshot-owned;
    // all snapshot fields are null for C.
    for delta in c_report["personal_state"]["deltas"].as_array().unwrap() {
        assert!(
            delta["snapshot"].is_null(),
            "reader C must not see reader B snapshot: {delta}"
        );
    }

    // Unauthenticated is rejected.
    let (status, _, _) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri(format!(
                "/api/v2/globalCblDefinitions/{SOURCE_DEF}/reconciliation"
            ))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn altered_sequence_and_personal_state_are_detected_and_attributed() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "recon2-authority").await;
    let reader_b = register(&state, "recon2-reader-b").await;
    let reader_c = register(&state, "recon2-reader-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;
    seed_migration_snapshot(&state).await;

    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let adoption_id = adopted["adoption_id"].as_i64().unwrap() as i32;
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;

    let (status, before) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/reconciliation"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{before}");
    let live_entries = before["personal_state"]["deltas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["live"].clone())
        .collect::<Vec<_>>();
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        r#"INSERT INTO global_cbl_personal_state_snapshots
           (definition_id, adoption_id, user_id, custom_cbl_list_id, definition_key, definition_identity_sequence, personal_state_json, captured_at)
           VALUES ($1,$2,$3,$4,$5,$6,$7,'2026-01-01 10:00:00+00')"#,
        &[
            &SOURCE_DEF,
            &adoption_id,
            &reader_b.id,
            &b_list_id,
            &"source_list:9201:deadbeef".to_string(),
            &before["live_ordered_identity_sequence"],
            &Value::Array(live_entries),
        ],
    )
    .await
    .unwrap();

    // Deliberately alter live definition sequence (identity-level change) and reader B personal state.
    conn.execute(
        "UPDATE global_cbl_definition_entries SET external_issue_identity_id = 8103, issue_id = 7103 WHERE definition_id = $1 AND position = 0",
        &[&SOURCE_DEF],
    )
    .await
    .unwrap();
    // Alter personal state: mark reader B's mapped issue for identity 8102 as read and rated via thread.
    // Reader B's issue for identity 8102 is issue 7202 (from seed).
    conn.execute(
        "UPDATE issues SET status = 'read', read_at = '2026-01-02 00:00:00+00' WHERE id = 7202",
        &[],
    )
    .await
    .unwrap();
    conn.execute("UPDATE threads SET last_rating = 5.0 WHERE id = 6102", &[])
        .await
        .unwrap();

    let (status, report) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/reconciliation"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["identity_sequence_changed"], true);
    let migrated = report["migrated_ordered_identity_sequence"]
        .as_array()
        .unwrap();
    let live = report["live_ordered_identity_sequence"].as_array().unwrap();
    assert_eq!(migrated[0]["identity_key"], "identity:8101");
    assert_eq!(live[0]["identity_key"], "identity:8103");
    assert!(
        report["personal_state"]["difference_count"]
            .as_i64()
            .unwrap()
            >= 1
    );

    // The delta is attributed to the right identity (8102) and includes reader B's mapped issue.
    let deltas = report["personal_state"]["deltas"].as_array().unwrap();
    let delta_8102 = deltas
        .iter()
        .find(|d| d["identity_key"] == "identity:8102")
        .expect("delta for identity:8102");
    assert_eq!(delta_8102["changed"], true);
    assert_eq!(delta_8102["snapshot"]["mapped_issue_id"], 7202);
    assert_eq!(delta_8102["live"]["mapped_issue_id"], 7202);
    assert_eq!(delta_8102["live"]["read_marker"]["read"], true);
    assert_eq!(delta_8102["live"]["rating"], 5.0);

    // Unrelated reader C still cannot see reader B's personal snapshot.
    let (status, c_report) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/reconciliation"),
        &reader_c,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{c_report}");
    assert_eq!(c_report["personal_state"]["has_snapshot"], false);
    assert!(c_report["personal_state"]["snapshot_id"].is_null());
}

#[tokio::test]
async fn removing_an_adoption_with_a_rollout_snapshot_cascades_cleanly() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "recon3-authority").await;
    let reader_b = register(&state, "recon3-reader-b").await;
    let reader_c = register(&state, "recon3-reader-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let adoption_id = adopted["adoption_id"].as_i64().unwrap() as i32;
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    conn.execute(
        r#"
        INSERT INTO global_cbl_personal_state_snapshots
          (definition_id, adoption_id, user_id, custom_cbl_list_id, definition_key, definition_identity_sequence, personal_state_json, captured_at)
        VALUES ($1,$2,$3,$4,$5,'[]','[]','2026-01-01 10:00:00+00')
        "#,
        &[
            &SOURCE_DEF,
            &adoption_id,
            &reader_b.id,
            &b_list_id,
            &"source_list:9201:deadbeef".to_string(),
        ],
    )
    .await
    .unwrap();

    // Contents stay immutable even though lifecycle removal is allowed.
    let update = conn
        .execute(
            "UPDATE global_cbl_personal_state_snapshots SET personal_state_json = '[]' WHERE adoption_id = $1",
            &[&adoption_id],
        )
        .await;
    assert!(update.is_err(), "snapshot contents must stay immutable");

    // Immutability guards snapshot contents; it must not block the owner's
    // adoption-removal lifecycle, which cascades through the participation list.
    let (status, _) = authed(
        &state,
        "DELETE",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{adoption_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let remaining: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_personal_state_snapshots WHERE adoption_id = $1",
            &[&adoption_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(remaining, 0, "snapshot cascades with the removed adoption");
}
