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
use serde_json::json;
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
async fn cycle_forming_shared_edit_fails_before_commit_for_every_adopter() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "live-cycle-authority").await;
    let reader_b = register(&state, "live-cycle-b").await;
    let reader_c = register(&state, "live-cycle-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    // A strict list in series order is cycle-safe for every adopter.
    let (status, created) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &authority,
        Some(json!({
            "name": "Strict Live",
            "description": null,
            "mode": "strict",
            "issue_ids": [7101, 7102]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let list_id = created["id"].as_i64().unwrap() as i32;
    let token = created["updated_at"].as_str().unwrap().to_owned();

    let conn = state.pool.get().await.unwrap();
    let definition_id: i32 = conn
        .query_one(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);
    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{definition_id}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;

    // Reversing a strict list fights each adopter's own series order:
    // the shared edit must fail before commit and change nothing.
    let (status, body) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &authority,
        Some(json!({
            "name": "Strict Live Reversed",
            "description": null,
            "mode": "strict",
            "issue_ids": [7102, 7101],
            "expected_updated_at": token
        })),
    )
    .await;
    assert!(
        status == StatusCode::CONFLICT || status == StatusCode::UNPROCESSABLE_ENTITY,
        "{status} {body}"
    );
    assert!(
        body.to_string().to_lowercase().contains("cycle"),
        "cycle-forming edit must be rejected as a cycle: {body}"
    );

    for (reader, id, expected) in [
        (&authority, list_id, vec![7101, 7102]),
        (&reader_b, b_list_id, vec![7201, 7202]),
    ] {
        let (status, list) = authed(
            &state,
            "GET",
            &format!("/api/v2/reading-lists/{id}"),
            reader,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{list}");
        assert_eq!(list["name"], "Strict Live", "nothing committed: {list}");
        assert_eq!(entry_issue_ids(&list), expected, "{list}");
    }
}
