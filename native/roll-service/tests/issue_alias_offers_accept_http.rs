#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Regression coverage for #4654: a previewed alias offer on the Edit Series
//! add-issues flow is accepted only through `accepted_alias_numbers`, and the
//! create must not silently swallow the offered number.

mod issue_alias_support;

use axum::body::to_bytes;
use axum::http::StatusCode;
use comicpile_roll_service::router;
use issue_alias_support::{
    authed, issue_order, seed_issue, seed_mapped_issue, seed_series_volume, seed_thread, setup_user,
};
use serde_json::{json, Value};
use tower::ServiceExt;

#[tokio::test]
async fn preview_offers_alias_for_same_comic_mapped_issue_and_requires_acceptance() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-alias").await;
    let thread_id = seed_thread(&state, user_id, "Editing series").await;
    seed_issue(&state, thread_id, "1", 1).await;
    seed_series_volume(&state, thread_id, "1001").await;
    let mapped_thread = seed_thread(&state, user_id, "Mapped series 101").await;
    let mapped_issue_id = seed_mapped_issue(&state, mapped_thread, user_id, "101", "1001", 1).await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "101-102"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let offers = body["alias_offers"].as_array().expect("alias offers");
    assert_eq!(offers.len(), 1, "{body}");
    assert_eq!(offers[0]["requested_issue_number"], "101");
    assert_eq!(offers[0]["existing_issue_id"], mapped_issue_id);
    assert!(offers[0]["evidence"].as_str().unwrap().contains("identity"));

    let blocked = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "101-102"}),
        ))
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::CONFLICT);
    let bytes = to_bytes(blocked.into_body(), 64 * 1024).await.unwrap();
    let blocked_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        blocked_body["detail"]
            .as_str()
            .unwrap()
            .contains("alias mapping"),
        "{blocked_body}"
    );
    assert_eq!(issue_order(&state, thread_id).await, vec!["1"]);

    let accepted = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({
                "issue_range": "101-102",
                "accepted_alias_numbers": ["101"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::CREATED);
    let bytes = to_bytes(accepted.into_body(), 64 * 1024).await.unwrap();
    let accepted_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(accepted_body["issues"].as_array().unwrap().len(), 1);
    assert_eq!(accepted_body["issues"][0]["issue_number"], "102");
    assert_eq!(issue_order(&state, thread_id).await, vec!["1", "102"]);
}
