#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Regression coverage for #6242: Edit Series add-issues alias offers must be
//! limited to the same comic (same provider volume), so an unrelated series
//! with the same issue number cannot block or silently swallow the create.
//! The #6564 accept-alias consistency regression lives in
//! `issue_alias_offers_accept_http.rs`.

mod issue_alias_support;

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use comicpile_roll_service::{router, AppState};
use issue_alias_support::{authed, issue_order, seed_issue, seed_mapped_issue, seed_series_volume, seed_thread, setup_user};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

#[tokio::test]
async fn mapped_issue_in_unrelated_series_does_not_block_create() {
    // #6242: adding X-Men Classic #50 must not alias Alpha Flight #50 merely
    // because that number is mapped in another owned series. Without a shared
    // volume identity there is no same-comic offer, so the create is free to
    // proceed instead of returning 409 or silently creating nothing.
    let (state, token, csrf, user_id, _guard) = setup_user("issue-6242-unrelated").await;
    let thread_id = seed_thread(&state, user_id, "X-Men Classic (1990 - 1995)").await;
    seed_issue(&state, thread_id, "1", 1).await;
    seed_series_volume(&state, thread_id, "1001").await;

    let alpha_flight = seed_thread(&state, user_id, "Alpha Flight (1983)").await;
    seed_series_volume(&state, alpha_flight, "2001").await;
    seed_mapped_issue(&state, alpha_flight, user_id, "50", "2001", 1).await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "50"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        body["alias_offers"].as_array().unwrap().is_empty(),
        "{body}"
    );

    let created = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "50"}),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let bytes = to_bytes(created.into_body(), 64 * 1024).await.unwrap();
    let created_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(created_body["issues"].as_array().unwrap().len(), 1);
    assert_eq!(created_body["issues"][0]["issue_number"], "50");
    assert_eq!(issue_order(&state, thread_id).await, vec!["1", "50"]);
}

#[tokio::test]
async fn same_comic_alias_is_detected_from_existing_issue_volume_evidence() {
    // A reader may have a mapped issue in the edited series without an
    // explicit thread series mapping; the issue's own volume identity must
    // still establish sameness for a genuine alias offer (#6242).
    let (state, token, csrf, user_id, _guard) = setup_user("issue-6242-same-comic").await;
    let thread_id = seed_thread(&state, user_id, "Daredevil (Vol. 1)").await;
    seed_issue(&state, thread_id, "1", 1).await;
    seed_mapped_issue(&state, thread_id, user_id, "233", "3001", 2).await;
    let other = seed_thread(&state, user_id, "Daredevil (Vol. 1) duplicates").await;
    seed_mapped_issue(&state, other, user_id, "234", "3001", 1).await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "234"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let offers = body["alias_offers"].as_array().expect("alias offers");
    assert_eq!(offers.len(), 1, "{body}");
    assert_eq!(offers[0]["requested_issue_number"], "234");

    let blocked = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "234"}),
        ))
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::CONFLICT);
    assert_eq!(issue_order(&state, thread_id).await, vec!["1", "233"]);

    let accepted = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({
                "issue_range": "234-235",
                "accepted_alias_numbers": ["234"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::CREATED);
    let bytes = to_bytes(accepted.into_body(), 64 * 1024).await.unwrap();
    let accepted_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(accepted_body["issues"][0]["issue_number"], "235");
    assert_eq!(
        issue_order(&state, thread_id).await,
        vec!["1", "233", "235"]
    );
}

#[tokio::test]
async fn accepted_alias_add_keeps_thread_issue_list_consistent() {
    // #6564: an alias-accepted (merged) issue row is invisible to the thread
    // issue list, so the collapsed header count and the expanded list never
    // disagree. The accepted-alias add must then reuse the offered source
    // issue without the invisible row blocking its own number: a merged row
    // is no more "existing" to the writer than it is to the reader.
    let (state, token, csrf, user_id, _guard) = setup_user("issue-6564-alias-accept").await;
    let thread_id = seed_thread(&state, user_id, "X-Men Unlimited").await;
    seed_series_volume(&state, thread_id, "3001").await;
    let canonical_id = seed_issue(&state, thread_id, "21", 1).await;
    seed_issue(&state, thread_id, "45", 2).await;
    // The invisible counted issue: a merged row pointing at the canonical
    // issue, exactly what duplicate reconciliation leaves behind. It must
    // stay out of the list and total_count.
    let merged_id = seed_issue(&state, thread_id, "1", 3).await;
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE issues SET merged_into_issue_id = $1, merged_at = NOW() WHERE id = $2",
            &[&canonical_id, &merged_id],
        )
        .await
        .unwrap();

    let listed = router(state.clone())
        .oneshot(authed(
            "GET",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(listed.status(), StatusCode::OK);
    let bytes = to_bytes(listed.into_body(), 64 * 1024).await.unwrap();
    let listed_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(listed_body["total_count"], 2, "{listed_body}");
    let numbers: Vec<&str> = listed_body["issues"]
        .as_array()
        .expect("thread issues")
        .iter()
        .map(|issue| issue["issue_number"].as_str().expect("issue number"))
        .collect();
    assert_eq!(numbers, vec!["21", "45"], "{listed_body}");

    // The alias source: another owned series with a confirmed identity
    // mapping for #1 in the same volume 3001.
    let other = seed_thread(&state, user_id, "X-Men Unlimited (alias source)").await;
    seed_mapped_issue(&state, other, user_id, "1", "3001", 1).await;

    // The preview offers #1 as an alias and reports only the two visible
    // issues in its expected_issue_ids freshness contract.
    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "1"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let preview_body: Value = serde_json::from_slice(&bytes).unwrap();
    let offers = preview_body["alias_offers"]
        .as_array()
        .expect("alias offers");
    assert_eq!(offers.len(), 1, "{preview_body}");
    assert_eq!(offers[0]["requested_issue_number"], "1");
    let expected_ids: Vec<i32> = preview_body["expected_issue_ids"]
        .as_array()
        .expect("expected issue ids")
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(expected_ids.len(), 2, "{preview_body}");
    assert!(!expected_ids.contains(&merged_id), "{preview_body}");

    // Accepting the alias reuses the source issue instead of creating a
    // physical duplicate: no row is created, and the list stays at two.
    let accepted = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({
                "issue_range": "1",
                "expected_issue_ids": expected_ids,
                "accepted_alias_numbers": ["1"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::CREATED);
    let bytes = to_bytes(accepted.into_body(), 64 * 1024).await.unwrap();
    let accepted_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        accepted_body["issues"]
            .as_array()
            .expect("no new issues")
            .len(),
        0,
        "{accepted_body}"
    );
    // The source issue is reused once; no physical duplicate was created.
    let source_rows = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT count(*) FROM issues WHERE issue_number = '1'", &[])
        .await
        .unwrap();
    assert_eq!(
        source_rows.get::<_, i64>(0),
        2,
        "the merged row plus the reused source issue"
    );
}
