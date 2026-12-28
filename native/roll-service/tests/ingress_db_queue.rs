#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Database-backed queue-entry and CBL-catalog regressions served
//! through the ingress router against disposable schemas.
#[path = "support/ingress_queue_entry.rs"]
mod ingress_queue_entry_support;
#[path = "support/ingress_queue.rs"]
mod ingress_queue_support;
#[path = "support/ingress.rs"]
mod ingress_support;

use ingress_queue_entry_support::*;
use ingress_queue_support::*;
use ingress_support::*;

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};

#[tokio::test]
async fn two_router_queue_entry_stack_repositions_without_path_extraction_500() {
    // Queue ordering is evaluated against the reading graph, so this test
    // runs on the canonical schema instead of the minimal hand-built one.
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let username = format!("queue-ingress-{}", std::process::id());
            let (access, csrf, user_id) = register_session(&username).await;
            seed_eligible_threads(user_id, &[(11, 1), (12, 2), (13, 3)]).await;

            let (status, body, text) = queue_request("GET", 13, &access, &csrf, None).await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(body["thread_id"], 13);
            assert_eq!(body["position"], 3);

            // One step up from 3 lands at 2, one step down lands back at 3.
            let (status, body, text) = queue_request(
                "PATCH",
                13,
                &access,
                &csrf,
                Some(serde_json::json!({"position": 2})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(body["thread_id"], 13);
            assert_eq!(body["position"], 2);
            assert_eq!(stored_order(user_id).await, vec![11, 13, 12]);

            let (status, body, text) = queue_request(
                "PATCH",
                13,
                &access,
                &csrf,
                Some(serde_json::json!({"position": 3})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(body["thread_id"], 13);
            assert_eq!(body["position"], 3);
            assert_eq!(stored_order(user_id).await, vec![11, 12, 13]);

            let (status, body, text) = queue_request(
                "PATCH",
                13,
                &access,
                &csrf,
                Some(serde_json::json!({"position": 1})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(body["thread_id"], 13);
            assert_eq!(body["position"], 1);
            assert_eq!(stored_order(user_id).await, vec![13, 11, 12]);

            let (status, body, text) = queue_request(
                "PATCH",
                13,
                &access,
                &csrf,
                Some(serde_json::json!({"position": 2_147_483_647})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(body["thread_id"], 13);
            assert_eq!(body["position"], 3);
            assert_eq!(stored_order(user_id).await, vec![11, 12, 13]);
        })
        .await;
}

#[tokio::test]
async fn roll_unsnooze_is_served_from_rust_ingress_against_postgres() {
    // Regression for #4589 review: the inner router had the route but this
    // Vercel entry did not, so browsers got the ingress 404 fallback.
    let url = disposable_schema_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let username = format!("unsnooze-ingress-{}", std::process::id());
            let (access, csrf, user_id) = register_session(&username).await;
            seed_threads(user_id, &[(21, 1)]).await;
            let request = |token: Option<&str>| {
                let mut builder = Request::builder()
                    .method("POST")
                    .uri("/api/v2/roll/unsnooze")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, format!("csrf_token={csrf}"))
                    .header("x-csrf-token", csrf.as_str());
                if let Some(token) = token {
                    builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
                }
                builder
                    .body(Body::from(serde_json::json!({"thread_id": 21}).to_string()))
                    .expect("unsnooze request")
            };
            // Unauthenticated reaches the dispatched handler's 401.
            let (status, _, _, text) = call_app(request(None)).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{text}");
            // Authenticated requests must reach the handler, never the
            // ingress 404 fallback. This ingress schema is deliberately
            // partial, so the handler may 5xx here; the full behavior is
            // covered against the canonical schema in the inner-router
            // tests (thread_ordering_v1_http).
            let (status, _, _, text) = call_app(request(Some(&access))).await;
            assert_ne!(status, StatusCode::NOT_FOUND, "{text}");
        })
        .await;
}

#[tokio::test]
async fn retired_v1_cbl_sources_discover_ingress_returns_404() {
    // #6766: the v1 CBL source discover read is retired. The Vercel entry
    // still routes /api/* to Rust, but the retired path is no longer mounted.
    let url = disposable_schema_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let (status, _, _, text) = call_app(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/issue-identity/cbl-sources?q=batman")
                    .body(Body::empty())
                    .expect("retired cbl discover request"),
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{text}");
            assert_eq!(text, r#"{"detail":"Not Found"}"#);
        })
        .await;
}

#[tokio::test]
async fn retired_v1_cbl_sources_discover_high_volume_path_returns_404() {
    // #6766: retired v1 discover path stays gone (no live handler).
    let url = disposable_schema_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let (status, _, _, text) = call_app(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/issue-identity/cbl-sources?q=batman&limit=25")
                    .body(Body::empty())
                    .expect("retired cbl discover request"),
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{text}");
            assert_eq!(text, r#"{"detail":"Not Found"}"#);
        })
        .await;
}

#[tokio::test]
async fn retired_v1_cbl_source_detail_ingress_returns_404() {
    // #6766: the v1 CBL source detail read is retired.
    let url = disposable_schema_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let (status, _, _, text) = call_app(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/issue-identity/cbl-sources/26?limit=10")
                    .body(Body::empty())
                    .expect("retired cbl detail request"),
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{text}");
            assert_eq!(text, r#"{"detail":"Not Found"}"#);
        })
        .await;
}
