#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6290 (replacement/adoption half): source replacement commit re-links
//! the target participation to the source's one shared definition and
//! Undo restores the exact prior link; source adoption commits resolve
//! or create that definition in the same transaction as the receipt.
//! The create/update/delete half lives in `global_cbl_live_path.rs`.

#[allow(dead_code)]
mod global_cbl_common;

use axum::http::StatusCode;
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

async fn count_where(
    state: &Arc<AppState>,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> i64 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(sql, params).await.unwrap().get(0)
}

/// Source entries for the seeded 9201 source list, resolving to each
/// reader's own issues through the confirmed external mappings.
async fn seed_source_entries(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        r#"
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (9801, 9201, 0, 'Shared Series (authority)', '1', 2020, 2020, 8101, 8100, NOW()),
          (9802, 9201, 1, 'Shared Series (authority)', '2', 2020, 2020, 8102, 8100, NOW()),
          (9803, 9201, 2, 'Shared Series (authority)', '3', 2020, 2020, 8103, 8100, NOW());
        "#,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn replacement_links_source_definition_and_undo_restores_prior_link() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "live-repl-authority").await;
    let reader_b = register(&state, "live-repl-b").await;
    let reader_c = register(&state, "live-repl-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;
    seed_source_entries(&state).await;

    // B adopts the source definition first; A's replacement must not
    // rewrite B's participation.
    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;

    // A replaces their *custom* list (9502, linked to CUSTOM_DEF) with
    // the source list 9201 content.
    let (status, preview) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists/9502/replacements:preview",
        &authority,
        Some(json!({
            "source_list_id": 9201,
            "series_decisions": {},
            "entry_decisions": {}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let after_ids: Vec<i64> = preview["after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["issue_id"].as_i64().unwrap())
        .collect();
    assert_eq!(after_ids, vec![7101, 7102, 7103], "{preview}");

    let (status, committed) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists/9502/replacements",
        &authority,
        Some(json!({
            "source_list_id": 9201,
            "content_hash": preview["content_hash"].clone(),
            "revision_sha": preview["revision_sha"].clone(),
            "expected_updated_at": preview["expected_updated_at"].clone(),
            "issue_ids": [7101, 7102, 7103],
            "confirm_manual_removals": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let snapshot_id = committed["snapshot_id"].as_i64().unwrap();
    let committed_at = committed["updated_at"].as_str().unwrap().to_owned();

    // The participation now adopts the source's shared definition; the
    // previous custom definition itself survives for future adopters.
    assert_eq!(
        count_where(
            &state,
            "SELECT count(*) FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = 9502 AND definition_id = $1",
            &[&SOURCE_DEF],
        )
        .await,
        1
    );
    assert_eq!(
        count_where(
            &state,
            "SELECT count(*) FROM global_cbl_definitions WHERE id = $1",
            &[&CUSTOM_DEF],
        )
        .await,
        1
    );

    // B's participation is untouched by A's replacement.
    let (status, b_list) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{b_list_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b_list}");
    assert_eq!(b_list["name"], "Shared Source Event");
    assert_eq!(entry_issue_ids(&b_list), vec![7201, 7202, 7203]);

    // Undo restores the entries and the exact prior definition link.
    let (status, undone) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists/9502/replacements:undo",
        &authority,
        Some(json!({
            "expected_updated_at": committed_at,
            "snapshot_id": snapshot_id
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{undone}");
    assert_eq!(undone["restored_issue_ids"], json!([7101, 7102]));
    assert_eq!(
        count_where(
            &state,
            "SELECT count(*) FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = 9502 AND definition_id = $1",
            &[&CUSTOM_DEF],
        )
        .await,
        1,
        "undo restores the prior shared-definition link"
    );
    let (status, restored) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/9502",
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["entries"][1]["gate"], "hold");
}

#[tokio::test]
async fn source_adoption_commit_resolves_or_creates_the_shared_definition() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "live-adopt-authority").await;
    let reader_b = register(&state, "live-adopt-b").await;
    let reader_c = register(&state, "live-adopt-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;
    seed_source_entries(&state).await;

    // B adopts source 9201 through the adoption-commit surface. The
    // seeded shared definition for that source already exists, so the
    // canonical list links to it instead of minting a second one.
    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists/9201/adoption-commits",
        &reader_b,
        Some(json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "hash-global",
            "revision_sha": "rev-global"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let canonical_id = body["custom_cbl_list_id"].as_i64().unwrap() as i32;
    assert!(canonical_id > 0, "{body}");
    assert_eq!(
        count_where(
            &state,
            "SELECT count(*) FROM global_cbl_definitions WHERE source_cbl_source_list_id = 9201",
            &[],
        )
        .await,
        1,
        "adoption resolves the existing source definition"
    );
    assert_eq!(
        count_where(
            &state,
            "SELECT count(*) FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1 AND definition_id = $2",
            &[&canonical_id, &SOURCE_DEF],
        )
        .await,
        1
    );

    // A brand-new source gets its definition created by the first
    // adoption commit, with entries from the current source rows.
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        r#"
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES (9202, 9101, 'Marvel/Fresh.cbl', 'Fresh Source', 1, 'hash-fresh', 'rev-fresh', TRUE, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES (9804, 9202, 0, 'Shared Series (reader c)', '1', 2020, 2020, 8101, 8100, NOW());
        "#,
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists/9202/adoption-commits",
        &reader_c,
        Some(json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "hash-fresh",
            "revision_sha": "rev-fresh"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let fresh_canonical = body["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let conn = state.pool.get().await.unwrap();
    let fresh_definition: Option<i32> = conn
        .query_opt(
            "SELECT id FROM global_cbl_definitions WHERE definition_key = 'source_list:9202'",
            &[],
        )
        .await
        .unwrap()
        .map(|row| row.get(0));
    let fresh_definition = fresh_definition.expect("first adoption creates the source definition");
    assert_eq!(
        count_where(
            &state,
            "SELECT count(*) FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1 AND definition_id = $2",
            &[&fresh_canonical, &fresh_definition],
        )
        .await,
        1
    );
    let externals: Vec<i32> = conn
        .query(
            "SELECT external_issue_identity_id FROM global_cbl_definition_entries \
             WHERE definition_id = $1 ORDER BY \"position\"",
            &[&fresh_definition],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(externals, vec![8101]);
    let _: Value = body;
}
