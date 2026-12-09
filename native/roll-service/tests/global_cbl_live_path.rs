#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6290: the existing v2 Reading List surface writes through the one
//! shared definition. Create makes a definition and adopts it for the
//! caller, authority updates propagate to every adopter atomically
//! (personal skips/overlaps preserved), non-authority adopters can only
//! change personal state, delete removes only the caller's adoption
//! (retiring the definition only for a sole-adopter authority), and
//! source adoption/replacement resolve or create the source definition
//! while keeping receipts, stable list ids, and Undo snapshots intact.
//!
//! Concurrent sibling PUTs with the same expected version produce
//! exactly one winner; the loser fails the stale-write guard.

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

async fn count_where(state: &Arc<AppState>, sql: &str, params: &[&(dyn tokio_postgres::types::ToSql + Sync)]) -> i64 {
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
async fn create_adopts_one_shared_definition_and_authority_update_propagates() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "live-authority").await;
    let reader_b = register(&state, "live-reader-b").await;
    let reader_c = register(&state, "live-reader-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    // Create through the existing v2 Reading List surface.
    let (status, created) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &authority,
        Some(json!({
            "name": "Live Created",
            "description": "made live",
            "mode": "loose",
            "issue_ids": [7101, 7102]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let list_id = created["id"].as_i64().unwrap() as i32;
    assert_eq!(entry_issue_ids(&created), vec![7101, 7102]);

    // Exactly one shared definition exists for this participation, with
    // authored entries mapped to canonical external identities.
    let conn = state.pool.get().await.unwrap();
    let definition_id: i32 = conn
        .query_one(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    let authored: Vec<(i32, Option<i32>)> = conn
        .query(
            "SELECT issue_id, external_issue_identity_id FROM global_cbl_definition_entries \
             WHERE definition_id = $1 ORDER BY \"position\"",
            &[&definition_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(authored, vec![(7101, Some(8101)), (7102, Some(8102))]);
    let authority_links: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions \
             WHERE authority_custom_cbl_list_id = $1 AND authority_user_id = $2",
            &[&list_id, &authority.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(authority_links, 1, "one shared definition per created list");
    drop(conn);

    // Reader B adopts the same definition: mapped to B's own issues.
    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{definition_id}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    assert_eq!(entry_issue_ids(&adopted["participation"]), vec![7201, 7202]);
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;

    // A non-authority adopter cannot overwrite the shared definition.
    let (status, body) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{b_list_id}"),
        &reader_b,
        Some(json!({
            "name": "Hijacked",
            "description": "made live",
            "mode": "loose",
            "issue_ids": [7201, 7202]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // But B may change only their personal skipped flag locally.
    let (status, b_list) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{b_list_id}"),
        &reader_b,
        Some(json!({
            "name": "Live Created",
            "description": "made live",
            "mode": "loose",
            "issue_ids": [7201, 7202],
            "entry_intents": {"7201": {"gate": "none", "skipped": true}}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b_list}");
    assert_eq!(b_list["entries"][0]["skipped"], true);

    // The authority's participation still shows its own (unskipped) state.
    let (status, a_list) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{list_id}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a_list}");
    assert_eq!(a_list["name"], "Live Created");
    assert_eq!(a_list["entries"][0]["skipped"], false);

    // Authority rename + reorder propagates to B atomically, preserving
    // B's personal skip on the issue that moved.
    let token = a_list["updated_at"].as_str().unwrap().to_owned();
    let (status, renamed) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &authority,
        Some(json!({
            "name": "Live Renamed",
            "description": "made live",
            "mode": "loose",
            "issue_ids": [7102, 7101],
            "expected_updated_at": token
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(entry_issue_ids(&renamed), vec![7102, 7101]);

    let (status, b_after) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{b_list_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b_after}");
    assert_eq!(b_after["name"], "Live Renamed");
    assert_eq!(entry_issue_ids(&b_after), vec![7202, 7201]);
    assert_eq!(
        b_after["entries"][1]["skipped"], true,
        "B personal skip survives the shared reorder"
    );

    // Replaying the pre-edit token is a stale-write conflict.
    let (status, stale) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &authority,
        Some(json!({
            "name": "Too Late",
            "description": "made live",
            "mode": "loose",
            "issue_ids": [7102, 7101],
            "expected_updated_at": token
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");
    assert!(
        stale.to_string().contains("reading_list_stale_write"),
        "{stale}"
    );
}

#[tokio::test]
async fn delete_removes_only_own_adoption_unless_sole_authority_retires() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "live-del-authority").await;
    let reader_b = register(&state, "live-del-b").await;
    let reader_c = register(&state, "live-del-c").await;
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
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;

    // B deletes their participation through the existing surface: only
    // B's adoption goes away; the definition and A's list are intact.
    let (status, _) = authed(
        &state,
        "DELETE",
        &format!("/api/v2/reading-lists/{b_list_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        count_where(
            &state,
            "SELECT count(*) FROM global_cbl_definitions WHERE id = $1",
            &[&SOURCE_DEF],
        )
        .await,
        1
    );
    let (status, a_list) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/9501",
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a_list}");
    assert_eq!(entry_issue_ids(&a_list), vec![7101, 7102, 7103]);

    // The authority deleting the last adoption retires the definition.
    let (status, _) = authed(
        &state,
        "DELETE",
        "/api/v2/reading-lists/9501",
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        count_where(
            &state,
            "SELECT count(*) FROM global_cbl_definitions WHERE id = $1",
            &[&SOURCE_DEF],
        )
        .await,
        0,
        "sole-adopter authority delete retires the shared definition"
    );
    let (status, _) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn concurrent_authority_puts_with_one_token_have_exactly_one_winner() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "live-race-authority").await;
    let reader_b = register(&state, "live-race-b").await;
    let reader_c = register(&state, "live-race-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    let (status, created) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &authority,
        Some(json!({
            "name": "Race List",
            "description": null,
            "mode": "loose",
            "issue_ids": [7101, 7102]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let list_id = created["id"].as_i64().unwrap() as i32;
    let token = created["updated_at"].as_str().unwrap().to_owned();

    let rename = |name: &'static str| {
        json!({
            "name": name,
            "description": null,
            "mode": "loose",
            "issue_ids": [7101, 7102],
            "expected_updated_at": token.clone()
        })
    };
    let race_uri = format!("/api/v2/reading-lists/{list_id}");
    let first = authed(
        &state,
        "PUT",
        &race_uri,
        &authority,
        Some(rename("Race Winner A")),
    );
    let second = authed(
        &state,
        "PUT",
        &race_uri,
        &authority,
        Some(rename("Race Winner B")),
    );
    let ((status_a, _), (status_b, _)) = tokio::join!(first, second);
    let mut statuses = vec![status_a, status_b];
    statuses.sort_by_key(|status| status.as_u16());
    assert_eq!(
        statuses,
        vec![StatusCode::OK, StatusCode::CONFLICT],
        "exactly one sibling writer wins the version token"
    );

    let (status, final_list) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{list_id}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{final_list}");
    let winner_name = if status_a == StatusCode::OK {
        "Race Winner A"
    } else {
        "Race Winner B"
    };
    assert_eq!(final_list["name"], winner_name);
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
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (9102, 'JoshCLWren/CBL-ReadingLists', 'rev-fresh', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES (9202, 9102, 'Marvel/Fresh.cbl', 'Fresh Source', 1, 'hash-fresh', 'rev-fresh', TRUE, NOW(), NOW());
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
