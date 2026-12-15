#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Database-backed thread-issue-list regressions served through the
//! ingress router against a disposable hand-built schema.
#[path = "support/ingress_queue.rs"]
mod ingress_queue_support;
#[path = "support/ingress.rs"]
mod ingress_support;

use ingress_queue_support::*;
use ingress_support::*;

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use serde_json::Value;
use tower::Service;

#[tokio::test]
async fn thread_issue_list_validation_errors_use_422_envelope_in_both_routers() {
    let url = disposable_schema_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let username = format!("thread-issues-validation-{}", std::process::id());
            let (access, _, user_id) = register_session(&username).await;
            seed_threads(user_id, &[(21, 1)]).await;

            let assert_validation_422 = |status: StatusCode,
                                         headers: &axum::http::HeaderMap,
                                         body: Value,
                                         text: &str,
                                         uri: &str| {
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {text}");
                assert_eq!(
                    headers
                        .get(header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok()),
                    Some("application/json"),
                    "{uri}: {text}"
                );
                assert_eq!(body["detail"], "Validation failed", "{uri}: {text}");
            };

            let mut router = app();
            for uri in [
                "/api/v2/threads/not-an-int/issues",
                "/api/v2/threads/21/issues?page_size=abc",
                "/api/v2/threads/21/issues?page_size=99999999999999999999",
                "/api/v2/threads/21/issues?page_size=0",
                "/api/v2/threads/21/issues?page_size=101",
                "/api/v2/threads/21/issues?status=invalid",
                // Invalid-UTF-8 path extraction must also use the 422 envelope.
                "/api/v2/threads/%FF/issues",
            ] {
                let request = Request::builder()
                    .method("GET")
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {access}"))
                    .body(Body::empty())
                    .expect("validation request");
                let response = router.call(request).await.expect("response");
                let status = response.status();
                let headers = response.headers().clone();
                let body = to_bytes(response.into_body(), 8192).await.expect("body");
                let text = String::from_utf8_lossy(&body).into_owned();
                let json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                assert_validation_422(status, &headers, json, &text, uri);
                router = app();
            }

            let (status, body, _, text) = call_app(
                Request::builder()
                    .method("GET")
                    .uri("/api/v2/threads/21/issues?page_token=bad")
                    .header(header::AUTHORIZATION, format!("Bearer {access}"))
                    .body(Body::empty())
                    .expect("bad token request"),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{text}");
            assert_eq!(body["detail"], "Invalid page_token format", "{text}");

            // Encoded-but-valid query values are form-decoded before
            // validation: `2%2C102` is the cursor `2,102` and `%72ead`
            // is `read`. Neither may fall into the 400/422 paths (#5318).
            for uri in [
                "/api/v2/threads/21/issues?page_token=2%2C102",
                "/api/v2/threads/21/issues?status=%72ead",
            ] {
                let (status, body, _, text) = call_app(
                    Request::builder()
                        .method("GET")
                        .uri(uri)
                        .header(header::AUTHORIZATION, format!("Bearer {access}"))
                        .body(Body::empty())
                        .expect("encoded query request"),
                )
                .await;
                assert_eq!(status, StatusCode::OK, "{uri}: {text}");
                assert_eq!(body["total_count"], 0, "{uri}: {text}");
            }
        })
        .await;
}

#[tokio::test]
async fn thread_issue_list_excludes_merged_alias_from_total_count() {
    // #6564: an accepted alias is merged into its canonical issue and must
    // not inflate the thread's collapsed header count or appear in the
    // expanded issue list. Both come from the same paginated read, so
    // exclude merged rows in one bounded statement.
    let url = disposable_schema_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let username = format!("thread-issues-merged-{}", std::process::id());
            let (access, _, user_id) = register_session(&username).await;
            seed_threads(user_id, &[(21, 1)]).await;

            let connection = TEST_ROLL_STATE
                .try_with(Clone::clone)
                .expect("test state")
                .pool
                .get()
                .await
                .expect("seed issues");
            for (id, position, status, merged_into) in [
                (101_i32, 1_i32, "unread", None),
                (102_i32, 2_i32, "read", None),
                (103_i32, 3_i32, "unread", Some(101_i32)),
            ] {
                let number = position.to_string();
                connection
                    .execute(
                        "INSERT INTO issues \
                         (id, thread_id, issue_number, position, status, merged_into_issue_id) \
                         VALUES ($1, 21, $2, $3, $4, $5)",
                        &[&id, &number, &position, &status, &merged_into],
                    )
                    .await
                    .expect("seed issue");
            }
            drop(connection);

            let (status, body, _, text) = call_app(
                Request::builder()
                    .method("GET")
                    .uri("/api/v2/threads/21/issues?page_size=100")
                    .header(header::AUTHORIZATION, format!("Bearer {access}"))
                    .body(Body::empty())
                    .expect("thread issues request"),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(
                body["total_count"], 2,
                "merged alias must not be counted: {text}"
            );
            let issues = body["issues"].as_array().expect("issue rows");
            assert_eq!(issues.len(), 2, "merged alias must not be listed: {text}");
            assert!(issues.iter().all(|row| row["id"] != 103), "{text}");
        })
        .await;
}

#[tokio::test]
async fn two_router_thread_issue_list_loads_authenticated_pages_from_rust() {
    let url = disposable_schema_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let username = format!("thread-issues-ingress-{}", std::process::id());
            let (access, _, user_id) = register_session(&username).await;
            seed_threads(user_id, &[(21, 1)]).await;

            let connection = TEST_ROLL_STATE
                .try_with(Clone::clone)
                .expect("test state")
                .pool
                .get()
                .await
                .expect("seed issues");
            for (id, position, status) in [
                (101_i32, 1_i32, "unread"),
                (102_i32, 2_i32, "read"),
                (103_i32, 3_i32, "unread"),
            ] {
                let thread_id = 21_i32;
                let issue_number = position.to_string();
                connection
                    .execute(
                        "INSERT INTO issues (id, thread_id, issue_number, position, status) \
                             VALUES ($1, $2, $3, $4, $5)",
                        &[&id, &thread_id, &issue_number, &position, &status],
                    )
                    .await
                    .expect("seed issue");
            }
            drop(connection);

            let request = |uri: String, token: &str| {
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("thread issues request")
            };
            let uri = "/api/v2/threads/21/issues?page_size=2";
            let initial = app()
                .call(request(uri.into(), &access))
                .await
                .expect("initial cacheable response");
            assert_eq!(initial.status(), StatusCode::OK);
            assert_eq!(
                initial.headers()[header::CACHE_CONTROL],
                "private, no-cache"
            );
            let validator = initial.headers()[header::ETAG].clone();
            let mut conditional = request(uri.into(), &access);
            conditional
                .headers_mut()
                .insert(header::IF_NONE_MATCH, validator.clone());
            let unchanged = app().call(conditional).await.expect("conditional response");
            assert_eq!(unchanged.status(), StatusCode::NOT_MODIFIED);
            assert_eq!(unchanged.headers()[header::ETAG], validator);
            assert!(to_bytes(unchanged.into_body(), 4096)
                .await
                .unwrap()
                .is_empty());

            let (status, first, _, text) = call_app(request(uri.into(), &access)).await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(first["total_count"], 3);
            assert_eq!(first["page_size"], 2);
            assert_eq!(first["issues"].as_array().expect("issue rows").len(), 2);
            assert_eq!(first["issues"][0]["issue_number"], "1");
            assert_eq!(first["issues"][1]["issue_number"], "2");
            let cursor = first["next_page_token"]
                .as_str()
                .expect("pagination cursor");
            assert_eq!(cursor, "2,102");

            let (status, next, _, text) = call_app(request(
                format!("/api/v2/threads/21/issues?page_size=2&page_token={cursor}"),
                &access,
            ))
            .await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(next["total_count"], 3);
            assert_eq!(next["issues"].as_array().expect("last page").len(), 1);
            assert_eq!(next["issues"][0]["issue_number"], "3");
            assert!(next["next_page_token"].is_null());

            let (status, unread, _, text) = call_app(request(
                "/api/v2/threads/21/issues?status=unread&page_size=100".into(),
                &access,
            ))
            .await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(unread["total_count"], 2);
            assert_eq!(unread["issues"].as_array().expect("filtered").len(), 2);

            let (status, missing, _, _) =
                call_app(request("/api/v2/threads/999/issues".into(), &access)).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert_eq!(missing["detail"], "Thread 999 not found");

            let other_name = format!("thread-issues-foreign-{}", std::process::id());
            let (other_access, _, _) = register_session(&other_name).await;
            let mut foreign = request(uri.into(), &other_access);
            foreign
                .headers_mut()
                .insert(header::IF_NONE_MATCH, validator);
            let denied = app().call(foreign).await.expect("foreign response");
            assert_eq!(denied.status(), StatusCode::NOT_FOUND);
            assert_eq!(denied.headers()[header::CACHE_CONTROL], "no-store");
            assert!(!denied.headers().contains_key(header::ETAG));
        })
        .await;
}

#[tokio::test]
async fn batch_get_reaches_real_thread_handler_without_relying_on_registration_syntax() {
    // #6753 uses a helper, not a literal .route() scanned above. A handler-
    // specific validation failure proves extraction, auth and dispatch.
    let url = disposable_schema_url().await;
    TEST_ROLL_STATE
        .scope(test_state(&url), async {
            let (access, csrf, _) = register_session("pilot-probe").await;
            let ids: Vec<i32> = (1..=201).collect();
            let (status, _, _, text) = call_app(
                Request::builder()
                    .method("POST")
                    .uri("/api/v2/threads:batchGet")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {access}"))
                    .header(header::COOKIE, format!("csrf_token={csrf}"))
                    .header("x-csrf-token", csrf)
                    .body(Body::from(
                        serde_json::json!({"thread_ids":ids}).to_string(),
                    ))
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{text}");
            assert!(text.contains("at most 200"), "{text}");
        })
        .await;
}
