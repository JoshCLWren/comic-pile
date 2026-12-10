//! Ingress HTTP cache-policy coverage split from the large native ingress
//! test module (file-size ratchet). These tests share the parent module's
//! database helpers through `super::*`.
use super::*;

#[tokio::test]
async fn ingress_health_and_unknown_paths_are_never_cached() {
    for (path, status) in [
        ("/api/v2/health", StatusCode::OK),
        ("/api/v2/nonexistent-cache-test", StatusCode::NOT_FOUND),
    ] {
        let response = app()
            .call(
                Request::builder()
                    .uri(path)
                    .header(header::IF_NONE_MATCH, "*")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("ingress response");
        assert_eq!(response.status(), status);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(!response.headers().contains_key(header::ETAG));
    }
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
            // #6564 regression: a merged/alias-accepted issue row must stay
            // out of the bounded list and total_count. Position 2 sits on the
            // tie-break boundary with #102 (same position), so a regression
            // would change the visible row order, not just the count.
            connection
                .execute(
                    "INSERT INTO issues (id, thread_id, issue_number, position, status, \
                                         merged_into_issue_id, merged_at) \
                     VALUES (104, 21, '1', 2, 'read', 102, now())",
                    &[],
                )
                .await
                .expect("seed merged alias issue");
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
