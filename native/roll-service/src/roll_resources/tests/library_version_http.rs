//! #7634: mounted Queue/graph revalidation skips both materialized readers.
use super::{Fixture, STORED_EPOCH};
use crate::{db, threads::PAGE_STATEMENTS_ISSUED};
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderValue, Request, StatusCode},
    response::Response,
};
use deadpool_postgres::Object;
use std::sync::atomic::Ordering;
use tower::ServiceExt;

const ROUTES: [&str; 2] = ["/api/v2/threads", "/api/v2/reading-graph"];

impl Fixture {
    async fn library_get(&self, uri: &str, token: &str, etag: Option<&HeaderValue>) -> Response {
        let mut request = Request::builder()
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        if let Some(etag) = etag {
            request = request.header(header::IF_NONE_MATCH, etag);
        }
        self.app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    async fn library_write(&self, sql: &str) {
        let connection = db::checkout(&self.state).await.expect("writer connection");
        connection.batch_execute(sql).await.expect(sql);
        drop(Object::take(connection));
    }
}

#[tokio::test]
async fn unchanged_library_304_skips_graph_and_list_queries() {
    let fixture = Fixture::start().await.expect("disposable Postgres fixture");
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    for uri in ROUTES {
        let (first, materialized) =
            db::snapshot_cost::measure(fixture.library_get(uri, &token, None)).await;
        assert_eq!(first.status(), StatusCode::OK, "{uri}");
        assert!(
            materialized.queries > 0,
            "the cold {uri} really reads the graph"
        );
        let etag = first.headers()[header::ETAG].clone();
        let pages = PAGE_STATEMENTS_ISSUED.load(Ordering::Relaxed);
        let version_queries = super::super::pool_version::pool_version_statements_issued();
        let started = std::time::Instant::now();
        let (response, cost) =
            db::snapshot_cost::measure(fixture.library_get(uri, &token, Some(&etag))).await;
        eprintln!("#7634 {uri} conditional read: {:?}", started.elapsed());
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED, "{uri}");
        assert_eq!(response.headers()[header::ETAG], etag);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-cache"
        );
        assert_eq!(response.headers()[header::VARY], "Authorization, Cookie");
        assert_eq!(cost.queries, 0, "no graph query on {uri}");
        assert_eq!(cost.result_bytes, 0);
        assert_eq!(
            PAGE_STATEMENTS_ISSUED.load(Ordering::Relaxed),
            pages,
            "no list query"
        );
        assert_eq!(
            super::super::pool_version::pool_version_statements_issued(),
            version_queries + 1
        );
        assert!(to_bytes(response.into_body(), 4096)
            .await
            .unwrap()
            .is_empty());

        let revoked = fixture.token("reader-one", "revoked-jti", STORED_EPOCH);
        let rejected = fixture.library_get(uri, &revoked, Some(&etag)).await;
        assert_eq!(rejected.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(rejected.headers()[header::CACHE_CONTROL], "no-store");
        let other = fixture.token("reader-two", "reader-two-jti", STORED_EPOCH);
        let response = fixture.library_get(uri, &other, Some(&etag)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_ne!(
            response.headers()[header::ETAG],
            etag,
            "reader-scoped validator"
        );
    }
}

#[tokio::test]
async fn every_library_writer_invalidates_both_routes() {
    let fixture = Fixture::start().await.expect("disposable Postgres fixture");
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let writers = [
        (
            "rate",
            "INSERT INTO events (user_id, type, die_after, timestamp) VALUES (1, 'rate', 6, NOW())",
        ),
        ("read", "UPDATE issues SET status = 'read' WHERE id = 600"),
        (
            "snooze",
            "INSERT INTO events (user_id, type, die_after, timestamp) VALUES (1, 'snooze', 6, NOW())",
        ),
        (
            "reorder",
            "UPDATE threads SET queue_position = 9 WHERE id = 60",
        ),
        (
            "Reading List create",
            "INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at) VALUES (900, 1, 'Order', NOW(), NOW())",
        ),
        (
            "Reading List entry",
            "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at) VALUES (900, 100, 1, NOW())",
        ),
        (
            "Reading List edit",
            "UPDATE custom_cbl_lists SET name = 'Renamed' WHERE id = 900",
        ),
        (
            "import",
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status) VALUES (800, 1, 'Imported', 1, 1, 10, 'active'); INSERT INTO issues (id, thread_id, position, status, issue_number, created_at) VALUES (8000, 800, 1, 'unread', '1', NOW())",
        ),
        (
            "Reading List delete",
            "DELETE FROM custom_cbl_lists WHERE id = 900",
        ),
        (
            "shared catalog",
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES ('comicvine', 'series', '7634-shared', '{}', NOW(), NOW())",
        ),
    ];
    for (writer, sql) in writers {
        let mut validators = Vec::new();
        for uri in ROUTES {
            let response = fixture.library_get(uri, &token, None).await;
            assert_eq!(response.status(), StatusCode::OK, "{uri} before {writer}");
            validators.push(response.headers()[header::ETAG].clone());
        }
        fixture.library_write(sql).await;
        for (uri, etag) in ROUTES.into_iter().zip(validators) {
            let response = fixture.library_get(uri, &token, Some(&etag)).await;
            assert_eq!(response.status(), StatusCode::OK, "{uri}: {writer}");
            assert_ne!(response.headers()[header::ETAG], etag, "{uri}: {writer}");
        }
    }
}

#[tokio::test]
async fn library_validators_bind_filters_cursor_and_validate_before_304() {
    let fixture = Fixture::start().await.expect("disposable Postgres fixture");
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let base = fixture.library_get(ROUTES[0], &token, None).await;
    let etag = base.headers()[header::ETAG].clone();
    for query in [
        "search=Saga",
        "sort=title",
        "browse=unmapped",
        "page_size=1",
        "collection=completed",
        "collection=excluded",
        "collection=stale&days=30",
    ] {
        let uri = format!("{}?{query}", ROUTES[0]);
        let response = fixture.library_get(&uri, &token, Some(&etag)).await;
        assert_eq!(response.status(), StatusCode::OK, "{query}");
        let variant = response.headers()[header::ETAG].clone();
        assert_ne!(variant, etag, "{query}");
        let pages = PAGE_STATEMENTS_ISSUED.load(Ordering::Relaxed);
        let (cached, cost) =
            db::snapshot_cost::measure(fixture.library_get(&uri, &token, Some(&variant))).await;
        assert_eq!(cached.status(), StatusCode::NOT_MODIFIED, "{query}");
        assert_eq!(cost.queries, 0, "{query}: no graph query");
        assert_eq!(
            PAGE_STATEMENTS_ISSUED.load(Ordering::Relaxed),
            pages,
            "{query}: no list query"
        );
    }
    let response = fixture
        .library_get("/api/v2/threads?page_size=1", &token, None)
        .await;
    let first_etag = response.headers()[header::ETAG].clone();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let cursor = body["next_page_token"].as_str().expect("another page");
    let next = format!("/api/v2/threads?page_size=1&page_token={cursor}");
    let response = fixture.library_get(&next, &token, Some(&first_etag)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let next_etag = response.headers()[header::ETAG].clone();
    assert_ne!(next_etag, first_etag);
    assert_eq!(
        fixture
            .library_get(&next, &token, Some(&next_etag))
            .await
            .status(),
        StatusCode::NOT_MODIFIED
    );
    for query in [
        "sort=bad",
        "page_token=bad",
        "page_size=0",
        "browse=bad",
        "collection_id=1",
    ] {
        let response = fixture
            .library_get(
                &format!("/api/v2/threads?{query}"),
                &token,
                Some(&HeaderValue::from_static("*")),
            )
            .await;
        assert!(response.status().is_client_error(), "{query}");
        assert!(!response.headers().contains_key(header::ETAG));
    }
    // Other readers' writes must not invalidate an unchanged library.
    fixture
        .library_write("UPDATE threads SET title = 'Other reader' WHERE id = 110")
        .await;
    assert_eq!(
        fixture
            .library_get(ROUTES[0], &token, Some(&etag))
            .await
            .status(),
        StatusCode::NOT_MODIFIED
    );
}

#[tokio::test]
async fn stale_frontier_changes_without_a_library_write() {
    let fixture = Fixture::start().await.expect("disposable Postgres fixture");
    fixture
        .library_write(
            "UPDATE threads SET last_activity_at = '2026-12-01 12:00:00+00' WHERE user_id = 1",
        )
        .await;
    let connection = db::checkout(&fixture.state).await.unwrap();
    let mut payloads = Vec::new();
    for instant in ["2026-12-31 11:59:59+00", "2026-12-31 12:00:01+00"] {
        // Move only the query's clock, never sleep or write between snapshots.
        let sql = super::super::pool_version::version_statement()
            .replace("NOW()", &format!("TIMESTAMPTZ '{instant}'"));
        let row = connection
            .query_one(
                &sql,
                &[
                    &"reader-one",
                    &"reader-one-jti",
                    &STORED_EPOCH,
                    &Some(30_i32),
                ],
            )
            .await
            .unwrap();
        let encoded: String = row.get(0);
        payloads.push(serde_json::from_str::<serde_json::Value>(&encoded).unwrap());
    }
    assert_eq!(payloads[0]["pool_version"], payloads[1]["pool_version"]);
    assert_eq!(payloads[0]["stale_boundary"], "");
    assert_ne!(payloads[0]["stale_boundary"], payloads[1]["stale_boundary"]);
    connection
        .batch_execute("SET enable_seqscan = off")
        .await
        .unwrap();
    let plan = connection
        .query(
            &format!(
                "EXPLAIN {}",
                super::super::pool_version::version_statement()
            ),
            &[
                &"reader-one",
                &"reader-one-jti",
                &STORED_EPOCH,
                &Some(30_i32),
            ],
        )
        .await
        .unwrap();
    for row in plan {
        let step: String = row.get(0);
        assert!(
            !step.contains("Seq Scan on threads"),
            "stale frontier needs an index path: {step}"
        );
    }
    drop(Object::take(connection));
}
