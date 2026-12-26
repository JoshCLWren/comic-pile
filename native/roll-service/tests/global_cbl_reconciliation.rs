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
use serde_json::Value;
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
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
          (custom_cbl_list_id, user_id, definition_key, created_at)
        VALUES (9501, $1, 'source_list:9201:deadbeef', '2026-01-01 10:00:00+00')
        ON CONFLICT (custom_cbl_list_id) DO NOTHING
        "#,
        &[&1_i32],
    )
    .await
    .unwrap();
    conn.execute(
        r#"
        INSERT INTO global_cbl_migration_snapshot_fields
          (snapshot_id, custom_cbl_list_id, user_id, name, description, mode,
           source_cbl_source_list_id, source_revision_sha, source_content_hash, entry_count)
        SELECT s.id, 9501, $1, 'Shared Source Event', 'source backed', 'loose',
               9201, 'rev-global', 'hash-global', 3
        FROM global_cbl_migration_snapshots s
        WHERE s.custom_cbl_list_id = 9501
        ON CONFLICT (snapshot_id) DO NOTHING
        "#,
        &[&1_i32],
    )
    .await
    .unwrap();
    conn.execute(
        r#"
        INSERT INTO global_cbl_migration_snapshot_entries
          (snapshot_id, ordinal, "position", issue_id, is_checkpoint, gate)
        SELECT s.id, v.ord, v.pos, v.issue, false, v.gate
        FROM global_cbl_migration_snapshots s
        CROSS JOIN (VALUES (0, 0, 7101, 'none'), (1, 1, 7102, 'after_previous'), (2, 2, 7103, 'none')) AS v(ord, pos, issue, gate)
        WHERE s.custom_cbl_list_id = 9501
        ON CONFLICT (snapshot_id, ordinal) DO NOTHING
        "#,
        &[],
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
    // The authority's personal list id is private to its owner.
    assert!(
        before["authority_custom_cbl_list_id"].is_null(),
        "reader B must not see the authority's personal list id: {before}"
    );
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
          (definition_id, adoption_id, user_id, custom_cbl_list_id, definition_key, captured_at)
        VALUES ($1,$2,$3,$4,$5,'2026-01-01 10:00:00+00')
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
    let snap_id: i32 = conn
        .query_one(
            "SELECT id FROM global_cbl_personal_state_snapshots WHERE adoption_id = $1",
            &[&adoption_id],
        )
        .await
        .unwrap()
        .get(0);
    let seq_json = before["live_ordered_identity_sequence"].clone();
    let state_json = Value::Array(live_entries.clone());
    let seq_count = seq_json.as_array().map(|a| a.len() as i32).unwrap_or(0);
    let state_count = state_json.as_array().map(|a| a.len() as i32).unwrap_or(0);
    conn.execute(
        "INSERT INTO global_cbl_personal_snapshot_copies (snapshot_id, sequence_entry_count, state_entry_count) VALUES ($1,$2,$3) ON CONFLICT (snapshot_id) DO NOTHING",
        &[&snap_id, &seq_count, &state_count],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO global_cbl_personal_snapshot_sequence_entries (snapshot_id, ordinal, \"position\", identity_key, external_issue_identity_id, issue_id, is_checkpoint, gate)          SELECT $1, x.ordinal, (x.e->>'position')::integer, x.e->>'identity_key', (x.e->>'external_issue_identity_id')::integer, (x.e->>'issue_id')::integer, COALESCE(x.e->>'is_checkpoint', 'false')::boolean, COALESCE(x.e->>'gate', 'none')          FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS x(e, ordinal)          ON CONFLICT (snapshot_id, ordinal) DO NOTHING",
        &[&snap_id, &seq_json],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO global_cbl_personal_snapshot_sequence_targets (snapshot_id, entry_ordinal, ordinal, issue_id)          SELECT $1, x.ordinal, t.ordinal, (t.v #>> '{}')::integer          FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS x(e, ordinal)          CROSS JOIN LATERAL jsonb_array_elements(x.e->'checkpoint_target_issue_ids') WITH ORDINALITY AS t(v, ordinal)          ON CONFLICT (snapshot_id, entry_ordinal, ordinal) DO NOTHING",
        &[&snap_id, &seq_json],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO global_cbl_personal_snapshot_states (snapshot_id, ordinal, identity_key, external_issue_identity_id, mapped_issue_id, effective_eligibility, rating, queue_thread_id, queue_membership, queue_position, read, read_at, read_at_style, read_issue_id, excluded, exclusion_id)          SELECT $1, x.ordinal, x.e->>'identity_key', (x.e->>'external_issue_identity_id')::integer, (x.e->>'mapped_issue_id')::integer, COALESCE(x.e->>'effective_eligibility', 'eligible'), (x.e->>'rating')::numeric, (x.e #>> '{queue,thread_id}')::integer, COALESCE(NULLIF(x.e #>> '{queue,membership}', ''), ''), (x.e #>> '{queue,position}')::integer, COALESCE((x.e #>> '{read_marker,read}')::boolean, false), r.read_at, CASE WHEN r.read_at IS NULL THEN NULL WHEN public.global_cbl_snapshot_read_at_text(r.read_at, 'iso') = r.read_at_text THEN 'iso' WHEN public.global_cbl_snapshot_read_at_text(r.read_at, 'pg') = r.read_at_text THEN 'pg' END, (x.e #>> '{read_marker,issue_id}')::integer, COALESCE((x.e #>> '{exclusion,excluded}')::boolean, false), (x.e #>> '{exclusion,exclusion_id}')::integer          FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS x(e, ordinal)          CROSS JOIN LATERAL (SELECT x.e #>> '{read_marker,read_at}' AS read_at_text, (x.e #>> '{read_marker,read_at}')::timestamptz AS read_at) r          ON CONFLICT (snapshot_id, ordinal) DO NOTHING",
        &[&snap_id, &state_json],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO global_cbl_personal_snapshot_state_dependencies (snapshot_id, state_ordinal, ordinal, issue_id)          SELECT $1, x.ordinal, d.ordinal, (d.v #>> '{}')::integer          FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS x(e, ordinal)          CROSS JOIN LATERAL jsonb_array_elements(x.e->'dependencies') WITH ORDINALITY AS d(v, ordinal)          ON CONFLICT (snapshot_id, state_ordinal, ordinal) DO NOTHING",
        &[&snap_id, &state_json],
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
    assert!(
        c_report["authority_custom_cbl_list_id"].is_null(),
        "reader C must not see the authority's personal list id: {c_report}"
    );

    // The authority still sees their own personal list id.
    let (status, authority_report) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/reconciliation"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{authority_report}");
    assert_eq!(
        authority_report["authority_custom_cbl_list_id"].as_i64(),
        Some(9501),
        "the authority keeps their own personal list id: {authority_report}"
    );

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
           (definition_id, adoption_id, user_id, custom_cbl_list_id, definition_key, captured_at)
           VALUES ($1,$2,$3,$4,$5,'2026-01-01 10:00:00+00')"#,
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
    let snap_id: i32 = conn
        .query_one(
            "SELECT id FROM global_cbl_personal_state_snapshots WHERE adoption_id = $1",
            &[&adoption_id],
        )
        .await
        .unwrap()
        .get(0);
    let seq_json = before["live_ordered_identity_sequence"].clone();
    let state_json = Value::Array(live_entries.clone());
    let seq_count = seq_json.as_array().map(|a| a.len() as i32).unwrap_or(0);
    let state_count = state_json.as_array().map(|a| a.len() as i32).unwrap_or(0);
    conn.execute(
        "INSERT INTO global_cbl_personal_snapshot_copies (snapshot_id, sequence_entry_count, state_entry_count) VALUES ($1,$2,$3) ON CONFLICT (snapshot_id) DO NOTHING",
        &[&snap_id, &seq_count, &state_count],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO global_cbl_personal_snapshot_sequence_entries (snapshot_id, ordinal, \"position\", identity_key, external_issue_identity_id, issue_id, is_checkpoint, gate)          SELECT $1, x.ordinal, (x.e->>'position')::integer, x.e->>'identity_key', (x.e->>'external_issue_identity_id')::integer, (x.e->>'issue_id')::integer, COALESCE(x.e->>'is_checkpoint', 'false')::boolean, COALESCE(x.e->>'gate', 'none')          FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS x(e, ordinal)          ON CONFLICT (snapshot_id, ordinal) DO NOTHING",
        &[&snap_id, &seq_json],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO global_cbl_personal_snapshot_sequence_targets (snapshot_id, entry_ordinal, ordinal, issue_id)          SELECT $1, x.ordinal, t.ordinal, (t.v #>> '{}')::integer          FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS x(e, ordinal)          CROSS JOIN LATERAL jsonb_array_elements(x.e->'checkpoint_target_issue_ids') WITH ORDINALITY AS t(v, ordinal)          ON CONFLICT (snapshot_id, entry_ordinal, ordinal) DO NOTHING",
        &[&snap_id, &seq_json],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO global_cbl_personal_snapshot_states (snapshot_id, ordinal, identity_key, external_issue_identity_id, mapped_issue_id, effective_eligibility, rating, queue_thread_id, queue_membership, queue_position, read, read_at, read_at_style, read_issue_id, excluded, exclusion_id)          SELECT $1, x.ordinal, x.e->>'identity_key', (x.e->>'external_issue_identity_id')::integer, (x.e->>'mapped_issue_id')::integer, COALESCE(x.e->>'effective_eligibility', 'eligible'), (x.e->>'rating')::numeric, (x.e #>> '{queue,thread_id}')::integer, COALESCE(NULLIF(x.e #>> '{queue,membership}', ''), ''), (x.e #>> '{queue,position}')::integer, COALESCE((x.e #>> '{read_marker,read}')::boolean, false), r.read_at, CASE WHEN r.read_at IS NULL THEN NULL WHEN public.global_cbl_snapshot_read_at_text(r.read_at, 'iso') = r.read_at_text THEN 'iso' WHEN public.global_cbl_snapshot_read_at_text(r.read_at, 'pg') = r.read_at_text THEN 'pg' END, (x.e #>> '{read_marker,issue_id}')::integer, COALESCE((x.e #>> '{exclusion,excluded}')::boolean, false), (x.e #>> '{exclusion,exclusion_id}')::integer          FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS x(e, ordinal)          CROSS JOIN LATERAL (SELECT x.e #>> '{read_marker,read_at}' AS read_at_text, (x.e #>> '{read_marker,read_at}')::timestamptz AS read_at) r          ON CONFLICT (snapshot_id, ordinal) DO NOTHING",
        &[&snap_id, &state_json],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO global_cbl_personal_snapshot_state_dependencies (snapshot_id, state_ordinal, ordinal, issue_id)          SELECT $1, x.ordinal, d.ordinal, (d.v #>> '{}')::integer          FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS x(e, ordinal)          CROSS JOIN LATERAL jsonb_array_elements(x.e->'dependencies') WITH ORDINALITY AS d(v, ordinal)          ON CONFLICT (snapshot_id, state_ordinal, ordinal) DO NOTHING",
        &[&snap_id, &state_json],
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
