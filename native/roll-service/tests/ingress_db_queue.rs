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
async fn cbl_sources_discover_is_served_from_rust_ingress_against_postgres() {
    // Regression for #5449: the bare `GET /api/v1/issue-identity/cbl-sources`
    // discover path must be registered in this Vercel entry and dispatched
    // to the Rust service, not fall through to the Rust JSON 404.
    let url = disposable_schema_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let username = format!("cbl-discover-ingress-{}", std::process::id());
            let (access, _csrf, _user_id) = register_session(&username).await;

            let connection = TEST_ROLL_STATE
                .try_with(Clone::clone)
                .expect("test state")
                .pool
                .get()
                .await
                .expect("seed connection");
            connection
                .batch_execute(
                    "INSERT INTO cbl_sources (id, repository, revision_sha) \
                     VALUES (1, '/mnt/bigdata/CBL-ReadingLists', 'abc123'); \
                     INSERT INTO cbl_source_lists \
                       (id, source_id, source_path, name, declared_issue_count, \
                        content_hash, revision_sha, active) \
                     VALUES \
                       (1, 1, 'DC/Batman (1940)/Batman.cbl', 'Batman 1940', 12, \
                        'h-bat', 'abc123', TRUE), \
                       (2, 1, 'DC/Batman (1940)/Batman Adventures.cbl', \
                        'Batman Adventures', 6, 'h-adv', 'abc123', TRUE), \
                       (3, 1, 'Marvel/X-Men.cbl', 'X-Men', 30, 'h-x', 'abc123', TRUE), \
                       (4, 1, 'DC/Archived.cbl', 'Archived Batman', 1, \
                        'h-arch', 'abc123', FALSE), \
                       (5, 1, 'DC/Special/100% Complete.cbl', '100% Complete', 2, \
                        'h-pct', 'abc123', TRUE), \
                       (6, 1, 'DC/Special/100X Complete.cbl', '100X Complete', 2, \
                        'h-pctx', 'abc123', TRUE), \
                       (7, 1, 'DC/Special/Under_score.cbl', 'Under_score', 3, \
                        'h-us', 'abc123', TRUE), \
                       (8, 1, 'DC/Special/UnderXscore.cbl', 'UnderXscore', 3, \
                        'h-usx', 'abc123', TRUE), \
                       (9, 1, 'DC/Special/Back\\Slash.cbl', 'Back\\Slash', 4, \
                        'h-bs', 'abc123', TRUE), \
                       (10, 1, 'DC/Special/BackSlash.cbl', 'BackSlash', 4, \
                        'h-bsx', 'abc123', TRUE);",
                )
                .await
                .expect("seed cbl catalog");
            drop(connection);

            // Without credentials the registered path must reach the
            // dispatched handler's 401, not the ingress 404 fallback.
            let (status, _, _, text) = call_app(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/issue-identity/cbl-sources?q=batman")
                    .body(Body::empty())
                    .expect("unauthenticated cbl discover request"),
            )
            .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{text}");

            let request = |uri: String| {
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {access}"))
                    .body(Body::empty())
                    .expect("cbl discover request")
            };

            let (status, body, _, text) =
                call_app(request("/api/v1/issue-identity/cbl-sources".into())).await;
            assert_eq!(status, StatusCode::OK, "{text}");
            let items = body.as_array().expect("discovery list");
            assert_eq!(items.len(), 9, "inactive lists must be excluded: {text}");
            assert!(
                items
                    .iter()
                    .all(|item| item["source_repository"] == "JoshCLWren/CBL-ReadingLists"),
                "mirror repositories must project to the public name: {text}"
            );

            // Regression for #5485: "Batman" (and case/substring variants) must
            // match active CBL source lists by name or source path, while other
            // terms continue to work. The inactive "Archived Batman" row must
            // remain excluded so results come from active catalog entries only.
            for query in ["batman", "Batman", "BATMAN", "Bat"] {
                let (status, body, _, text) = call_app(request(format!(
                    "/api/v1/issue-identity/cbl-sources?q={query}"
                )))
                .await;
                assert_eq!(status, StatusCode::OK, "{query}: {text}");
                let items = body.as_array().expect("filtered discovery list");
                assert!(
                    !items.is_empty(),
                    "search for {query:?} must return Batman results (#5485): {text}"
                );
                assert!(
                    items.iter().all(|item| {
                        item["name"]
                            .as_str()
                            .unwrap_or_default()
                            .to_ascii_lowercase()
                            .contains("bat")
                            || item["source_path"]
                                .as_str()
                                .unwrap_or_default()
                                .to_ascii_lowercase()
                                .contains("bat")
                    }),
                    "all results for {query:?} must match the Batman term: {text}"
                );
                assert!(
                    items.iter().all(|item| item["name"] != "Archived Batman"),
                    "inactive lists must stay excluded for {query:?}: {text}"
                );
            }

            // Literal LIKE metacharacters must be escaped so user terms match
            // %, _, and \ characters exactly (not as SQL wildcards/escapes).
            for (query, expected_name, excluded_name) in [
                ("100%25", "100% Complete", "100X Complete"),
                ("Under_score", "Under_score", "UnderXscore"),
                ("Back%5CSlash", "Back\\Slash", "BackSlash"),
            ] {
                let (status, body, _, text) = call_app(request(format!(
                    "/api/v1/issue-identity/cbl-sources?q={query}"
                )))
                .await;
                assert_eq!(status, StatusCode::OK, "{query}: {text}");
                let items = body.as_array().expect("filtered discovery list");
                assert!(
                    items.iter().any(|item| item["name"] == expected_name),
                    "literal search {query:?} must match {expected_name:?}: {text}"
                );
                assert!(
                    items.iter().all(|item| item["name"] != excluded_name),
                    "literal search {query:?} must not wildcard-match {excluded_name:?}: {text}"
                );
            }

            let (status, body, _, text) = call_app(request(
                "/api/v1/issue-identity/cbl-sources?q=batman&limit=1".into(),
            ))
            .await;
            assert_eq!(status, StatusCode::OK, "{text}");
            let items = body.as_array().expect("filtered discovery list");
            assert_eq!(items.len(), 1, "limit must bound the search: {text}");
            assert_eq!(items[0]["name"], "Batman 1940", "{text}");
            assert_eq!(
                items[0]["source_path"], "DC/Batman (1940)/Batman.cbl",
                "discovery keeps the raw stored path: {text}"
            );
            assert_eq!(items[0]["declared_issue_count"], 12, "{text}");
        })
        .await;
}

#[tokio::test]
async fn cbl_sources_discover_high_volume_batman_catalog_returns_bounded_active_results() {
    // Regression for #5485: a realistic catalog has hundreds of Batman
    // sources, many inactive or with NULL entry counts. Searches for
    // "Batman"/"batman"/"Bat" must still return a full page of ACTIVE
    // matches while narrow terms ("Teen Titans", "X-Men") keep working.
    let url = disposable_schema_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let username = format!("cbl-discover-volume-{}", std::process::id());
            let (access, _csrf, _user_id) = register_session(&username).await;
            let connection = TEST_ROLL_STATE
                .try_with(Clone::clone)
                .expect("test state")
                .pool
                .get()
                .await
                .expect("seed connection");
            connection
                .batch_execute(
                    "INSERT INTO cbl_sources (id, repository, revision_sha) \
                     VALUES (1, '/mnt/bigdata/CBL-ReadingLists', 'abc123'); \
                     INSERT INTO cbl_source_lists \
                       (id, source_id, source_path, name, declared_issue_count, \
                        content_hash, revision_sha, active) \
                     SELECT n, 1, 'DC/Batman/Batman Run ' || lpad(n::text, 3, '0') || '.cbl', \
                            'Batman Run ' || lpad(n::text, 3, '0'), \
                            CASE WHEN n % 7 = 0 THEN NULL ELSE n END, \
                            'h' || n, 'abc123', TRUE \
                     FROM generate_series(1, 120) AS n; \
                     INSERT INTO cbl_source_lists \
                       (id, source_id, source_path, name, declared_issue_count, \
                        content_hash, revision_sha, active) \
                     SELECT 200 + n, 1, 'DC/Old/Batman Old ' || n || '.cbl', \
                            'AAA Batman Archived ' || n, 3, 'ha' || n, 'abc123', FALSE \
                     FROM generate_series(1, 60) AS n; \
                     INSERT INTO cbl_source_lists \
                       (id, source_id, source_path, name, declared_issue_count, \
                        content_hash, revision_sha, active) \
                     SELECT 300 + n, 1, 'DC/Batman/Crossovers/Event ' || n || '.cbl', \
                            'Event ' || n, 5, 'hp' || n, 'abc123', TRUE \
                     FROM generate_series(1, 40) AS n; \
                     INSERT INTO cbl_source_lists \
                       (id, source_id, source_path, name, declared_issue_count, \
                        content_hash, revision_sha, active) \
                     VALUES \
                       (400, 1, 'DC/Teen Titans/Teen Titans.cbl', 'Teen Titans', 9, 'ht', 'abc123', TRUE), \
                       (401, 1, 'Marvel/X-Men/X-Men 1963.cbl', 'X-Men 1963', 9, 'hx1', 'abc123', TRUE), \
                       (402, 1, 'Marvel/X-Men/X-Men 1991.cbl', 'X-Men 1991', NULL, 'hx2', 'abc123', TRUE);",
                )
                .await
                .expect("seed high-volume cbl catalog");
            drop(connection);

            let request = |uri: String| {
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {access}"))
                    .body(Body::empty())
                    .expect("cbl discover request")
            };

            for (query, limit, expected) in [
                ("Batman", 25, 25),
                ("batman", 25, 25),
                ("Bat", 25, 25),
                ("Batman", 100, 100),
                ("Teen%20Titans", 25, 1),
                ("X-Men", 25, 2),
            ] {
                let (status, body, _, text) = call_app(request(format!(
                    "/api/v1/issue-identity/cbl-sources?q={query}&limit={limit}"
                )))
                .await;
                assert_eq!(status, StatusCode::OK, "{query}/{limit}: {text}");
                let items = body.as_array().expect("discovery list");
                assert_eq!(items.len(), expected, "{query}/{limit}: {text}");
                assert!(
                    items.iter().all(|item| !item["name"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("Archived")),
                    "inactive rows must be excluded for {query}: {text}"
                );
            }
        })
        .await;
}

#[tokio::test]
async fn cbl_source_detail_is_served_from_rust_ingress_against_postgres() {
    // Deterministic DB-backed regression for #5484: the source-detail path
    // must be registered in this Vercel entry and dispatched to the Rust
    // get_cbl_source_list handler (not fall through to native_not_found).
    // Drive the real handler against a disposable schema and assert the
    // projected detail plus ordered entries, including Comic Vine IDs.
    let url = disposable_schema_url().await;
    let state = test_state(&url);
    TEST_ROLL_STATE
        .scope(state, async {
            let username = format!("cbl-detail-ingress-{}", std::process::id());
            let (access, _csrf, _user_id) = register_session(&username).await;

            let connection = TEST_ROLL_STATE
                .try_with(Clone::clone)
                .expect("test state")
                .pool
                .get()
                .await
                .expect("seed connection");
            connection
                .batch_execute(
                    "INSERT INTO cbl_sources (id, repository, revision_sha) \
                     VALUES (1, '/mnt/bigdata/CBL-ReadingLists', 'abc123'); \
                     INSERT INTO cbl_source_lists \
                       (id, source_id, source_path, name, declared_issue_count, \
                        content_hash, revision_sha, active) \
                     VALUES \
                       (26, 1, 'BPRD/Plague of Frogs/Omnibus Vol 3.cbl', \
                        'B.P.R.D. Plague of Frogs Omnibus Vol. 3', 2, \
                        'h-bprd', 'abc123', TRUE); \
                     INSERT INTO external_identities \
                       (id, provider, entity_type, external_id) \
                     VALUES \
                       (10, 'comicvine', 'issue', '4000-1'), \
                       (11, 'comicvine', 'series', '4050-1'); \
                     INSERT INTO cbl_source_entries \
                       (id, list_id, position, series_name, issue_number, \
                        volume_year, publication_year, \
                        external_issue_identity_id, external_series_identity_id) \
                     VALUES \
                       (1, 26, 1, 'B.P.R.D.', '1', 2002, 2003, 10, 11), \
                       (2, 26, 2, 'B.P.R.D.', '2', NULL, 2004, NULL, 11);",
                )
                .await
                .expect("seed cbl source detail");
            drop(connection);

            // Without credentials the registered path reaches the handler's
            // 401, not the ingress 404 fallback.
            let (status, _, _, text) = call_app(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/issue-identity/cbl-sources/26")
                    .body(Body::empty())
                    .expect("unauthenticated cbl detail request"),
            )
            .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{text}");

            let (status, body, _, text) = call_app(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/issue-identity/cbl-sources/26?limit=10")
                    .header(header::AUTHORIZATION, format!("Bearer {access}"))
                    .body(Body::empty())
                    .expect("authenticated cbl detail request"),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{text}");
            assert_eq!(body["id"], 26, "{text}");
            assert_eq!(
                body["name"], "B.P.R.D. Plague of Frogs Omnibus Vol. 3",
                "{text}"
            );
            assert_eq!(
                body["source_repository"], "JoshCLWren/CBL-ReadingLists",
                "mirror repository must project to public name: {text}"
            );
            assert_eq!(
                body["source_path"], "BPRD/Plague of Frogs/Omnibus Vol 3.cbl",
                "detail keeps the raw source path: {text}"
            );
            assert_eq!(body["entries_total"], 2, "{text}");
            let entries = body["entries"].as_array().expect("ordered entries");
            assert_eq!(entries.len(), 2, "{text}");
            assert_eq!(entries[0]["position"], 1, "{text}");
            assert_eq!(entries[0]["comicvine_issue_id"], "4000-1", "{text}");
            assert_eq!(entries[0]["comicvine_volume_id"], "4050-1", "{text}");
            assert_eq!(entries[1]["position"], 2, "{text}");
            assert!(
                entries[1]["comicvine_issue_id"].is_null(),
                "unmapped entry must have no comicvine issue id: {text}"
            );
        })
        .await;
}
