#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7229: an explicit reader preference for the default reading-list mode
//! governs future manual and adopted lists. A reader without the preference
//! keeps the existing behavior (#7227 owner decision): manual lists default
//! to strict and adoption seeds the definition's authored mode, so the
//! feature never changes an unrequested account default.

#[allow(dead_code)]
mod global_cbl_common;

use axum::http::StatusCode;
use comicpile_roll_service::{test_support, AppState};
use global_cbl_common::{authed, register, seed_world, CUSTOM_DEF};
use serde_json::{json, Value};
use std::sync::Arc;

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn list_mode(
    state: &Arc<AppState>,
    reader: &global_cbl_common::Reader,
    list_id: i64,
) -> Value {
    let (status, list) = authed(
        state,
        "GET",
        &format!("/api/v2/reading-lists/{list_id}"),
        reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list
}

#[tokio::test]
async fn explicit_preference_governs_new_manual_and_adopted_lists() {
    let (state, _guard) = database().await;
    let authority = register(&state, "mode-pref-authority").await;
    let chooser = register(&state, "mode-pref-chooser").await;
    let unset = register(&state, "mode-pref-unset").await;
    seed_world(&state, authority.id, chooser.id, unset.id).await;

    // The explicit preference persists through the v2 endpoint.
    let (status, patched) = authed(
        &state,
        "PATCH",
        "/api/v2/users/me/preferences",
        &chooser,
        Some(json!({"default_reading_list_mode": "loose"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["default_reading_list_mode"], "loose");

    // A manual list created without a mode starts in the preferred default.
    let (status, created) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &chooser,
        Some(json!({"name": "Chosen loose", "issue_ids": [7201, 7202]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["mode"], "loose");

    // Adoption applies the explicit preference over the template's authored
    // strict mode: a template may suggest an adoption default but never
    // overrides a personal choice (#7229 A4/A6, #7227).
    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{CUSTOM_DEF}/adoptions"),
        &chooser,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let list = list_mode(
        &state,
        &chooser,
        adopted["custom_cbl_list_id"].as_i64().unwrap(),
    )
    .await;
    assert_eq!(list["mode"], "loose");

    // A reader without the preference keeps every existing default: the
    // effective personal default reads strict, a modeless manual list is
    // strict, and adoption seeds the definition's authored mode.
    let (status, pref) = authed(&state, "GET", "/api/v2/users/me/preferences", &unset, None).await;
    assert_eq!(status, StatusCode::OK, "{pref}");
    assert_eq!(pref["default_reading_list_mode"], "strict");

    let (status, created) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &unset,
        Some(json!({"name": "Unset strict", "issue_ids": [7301, 7302]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["mode"], "strict");

    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{CUSTOM_DEF}/adoptions"),
        &unset,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let list = list_mode(
        &state,
        &unset,
        adopted["custom_cbl_list_id"].as_i64().unwrap(),
    )
    .await;
    assert_eq!(
        list["mode"], "strict",
        "an unset preference keeps the template-seeded adoption default (#7227)"
    );
}
