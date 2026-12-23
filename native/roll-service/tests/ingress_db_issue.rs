#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Consolidated issue-ingress regressions (migrated from the retired
//! `api/native_issue.rs` entrypoint) against a disposable schema.

#[path = "support/ingress_issue.rs"]
mod ingress_issue_support;
#[path = "support/ingress.rs"]
mod ingress_support;

use ingress_issue_support::*;
use ingress_support::*;

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};

#[tokio::test]
async fn consolidated_ingress_patches_issue_without_double_url_param_500() {
    let url = disposable_issue_schema_url().await;
    TEST_ROLL_STATE
        .scope(test_state(&url), async {
            let username = format!("issue-ingress-{}", std::process::id());
            let (access, csrf) = registered_session(&username, "198.51.100.21", 40, 401).await;
            let (status, body, _, text) = call_app(authed(
                "PATCH",
                "/api/v2/issues/401",
                &access,
                &csrf,
                r#"{"status":"read","idempotency_key":"ingress-issue-012345"}"#,
            ))
            .await;
            assert_not_path_extraction_500(status, &text);
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(body["issue"]["issue_id"], 401);
            assert_eq!(body["issue"]["status"], "read");
        })
        .await;
}

#[tokio::test]
async fn consolidated_ingress_serves_owner_scoped_issue_cards() {
    let url = disposable_issue_schema_url().await;
    TEST_ROLL_STATE
        .scope(test_state(&url), async {
            let username = format!("issue-cards-ingress-{}", std::process::id());
            let (access, csrf) = registered_session(&username, "198.51.100.22", 50, 501).await;
            let (status, body, _, text) = call_app(authed(
                "POST",
                "/api/v2/issues/cards",
                &access,
                &csrf,
                r#"{"issue_ids":[501,999999]}"#,
            ))
            .await;
            assert_not_path_extraction_500(status, &text);
            assert_eq!(status, StatusCode::OK, "{text}");
            let items = body["items"].as_array().expect("items");
            assert_eq!(items.len(), 1, "foreign or missing ids are omitted: {text}");
            assert_eq!(items[0]["issue_id"], 501);
            assert_eq!(items[0]["thread_id"], 50);
        })
        .await;
}

#[tokio::test]
async fn consolidated_ingress_rejects_unauthorized_issue_writes() {
    let url = disposable_issue_schema_url().await;
    TEST_ROLL_STATE
        .scope(test_state(&url), async {
            let username = format!("issue-authz-ingress-{}", std::process::id());
            let (access, csrf) = registered_session(&username, "198.51.100.23", 60, 601).await;
            for (method, uri, body) in [
                (
                    "PATCH",
                    "/api/v2/issues/601",
                    r#"{"status":"read","idempotency_key":"ingress-issue-authz-1"}"#,
                ),
                ("POST", "/api/v2/issues/cards", r#"{"issue_ids":[601]}"#),
            ] {
                // No bearer token: unauthenticated.
                let (status, _, _, text) = call_app(
                    Request::builder()
                        .method(method)
                        .uri(uri)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(body))
                        .expect("anonymous request"),
                )
                .await;
                assert_not_path_extraction_500(status, &text);
                assert!(
                    matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN),
                    "{method} {uri} anonymous: {status} {text}"
                );
                // Bearer without the CSRF double-submit pair is rejected.
                let (status, _, _, text) = call_app(
                    Request::builder()
                        .method(method)
                        .uri(uri)
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, format!("Bearer {access}"))
                        .body(Body::from(body))
                        .expect("csrf-less request"),
                )
                .await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri} csrf: {text}");
            }
            // The failed writes must not have mutated the issue.
            let connection = TEST_ROLL_STATE
                .try_with(Clone::clone)
                .expect("test state")
                .pool
                .get()
                .await
                .expect("verify connection");
            let status: String = connection
                .query_one("SELECT status FROM issues WHERE id = 601", &[])
                .await
                .expect("issue row")
                .get(0);
            assert_eq!(status, "unread");
            let _ = csrf;
        })
        .await;
}

#[tokio::test]
async fn consolidated_ingress_restricts_issue_write_methods() {
    let url = disposable_issue_schema_url().await;
    TEST_ROLL_STATE
        .scope(test_state(&url), async {
            let username = format!("issue-method-ingress-{}", std::process::id());
            let (access, csrf) = registered_session(&username, "198.51.100.24", 70, 701).await;
            for (method, uri) in [
                ("PUT", "/api/v2/issues/701"),
                ("POST", "/api/v2/issues/701"),
                ("PUT", "/api/v2/issues/cards"),
                ("PATCH", "/api/v2/issues/cards"),
                ("DELETE", "/api/v2/issues/cards"),
            ] {
                let (status, _, _, text) =
                    call_app(authed(method, uri, &access, &csrf, "{}")).await;
                assert_eq!(
                    status,
                    StatusCode::METHOD_NOT_ALLOWED,
                    "{method} {uri}: {text}"
                );
            }
        })
        .await;
}
