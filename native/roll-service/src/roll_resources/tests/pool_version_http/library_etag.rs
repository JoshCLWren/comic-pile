//! #7634: mounted reads must revalidate before loading a page or snapshot.
use super::{pool_version_statements_issued, Fixture, STORED_EPOCH};
use crate::{db::snapshot_cost, threads::PAGE_STATEMENTS_ISSUED};
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderValue, Request, StatusCode},
    response::Response,
};
use std::sync::atomic::Ordering;
use tower::ServiceExt;

const THREADS: &str = "/api/v2/threads";
const GRAPH: &str = "/api/v2/reading-graph";

impl Fixture {
    async fn revalidate(&self, uri: &str, token: &str, tag: &HeaderValue) -> Response {
        let request = Request::builder()
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::IF_NONE_MATCH, tag)
            .body(Body::empty())
            .unwrap();
        self.app.clone().oneshot(request).await.unwrap()
    }

    async fn assert_cheap(&self, uri: &str, token: &str, tag: &HeaderValue) {
        let pages = PAGE_STATEMENTS_ISSUED.load(Ordering::Relaxed);
        let versions = pool_version_statements_issued();
        let (response, cost) = snapshot_cost::measure(self.revalidate(uri, token, tag)).await;
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED, "{uri}");
        assert_eq!(response.headers()[header::ETAG], tag);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-cache"
        );
        assert_eq!(response.headers()[header::VARY], "Authorization, Cookie");
        assert!(to_bytes(response.into_body(), 0).await.unwrap().is_empty());
        assert_eq!(pool_version_statements_issued(), versions + 1);
        assert_eq!(PAGE_STATEMENTS_ISSUED.load(Ordering::Relaxed), pages);
        assert_eq!(cost.queries, 0);
        assert_eq!(cost.result_bytes, 0);
    }
}

#[tokio::test]
async fn unchanged_reads_skip_both_expensive_queries_after_authentication() {
    let fixture = Fixture::start().await.expect("Postgres fixture");
    let token = fixture.token("reader-one", "valid", STORED_EPOCH);
    let revoked = fixture.token("reader-one", "revoked-jti", STORED_EPOCH);
    let other = fixture.token("reader-two", "other", STORED_EPOCH);
    for uri in [
        THREADS,
        GRAPH,
        "/api/v2/threads?collection=completed",
        "/api/v2/threads?collection=excluded",
        "/api/v2/threads?collection=stale&days=1",
    ] {
        let pages = PAGE_STATEMENTS_ISSUED.load(Ordering::Relaxed);
        let ((status, headers, _), cost) =
            snapshot_cost::measure(fixture.get_raw(uri, Some(&token))).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        if matches!(uri, THREADS | GRAPH) {
            assert_eq!(cost.queries, 1);
        }
        if uri == THREADS {
            assert_eq!(PAGE_STATEMENTS_ISSUED.load(Ordering::Relaxed), pages + 1);
        }
        let tag = &headers[header::ETAG];
        fixture.assert_cheap(uri, &token, tag).await;
        let denied = fixture.revalidate(uri, &revoked, tag).await;
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(denied.headers()[header::CACHE_CONTROL], "no-store");
        let isolated = fixture.revalidate(uri, &other, tag).await;
        assert_eq!(isolated.status(), StatusCode::OK);
        assert_ne!(isolated.headers()[header::ETAG], tag);
    }
}

#[tokio::test]
async fn validators_bind_resource_filters_and_cursor_and_preserve_validation() {
    let fixture = Fixture::start().await.expect("Postgres fixture");
    let token = fixture.token("reader-one", "valid", STORED_EPOCH);
    let first = "/api/v2/threads?page_size=1";
    let (_, headers, body) = fixture.get_raw(first, Some(&token)).await;
    let tag = &headers[header::ETAG];
    let cursor = body["next_page_token"].as_str().unwrap();
    let second = format!("{first}&page_token={cursor}");
    for uri in [
        second.as_str(),
        "/api/v2/threads?page_size=1&search=Saga",
        THREADS,
        GRAPH,
    ] {
        let response = fixture.revalidate(uri, &token, tag).await;
        assert_eq!(response.status(), StatusCode::OK);
        let new_tag = &response.headers()[header::ETAG];
        assert_ne!(new_tag, tag);
        fixture.assert_cheap(uri, &token, new_tag).await;
    }
    let invalid = fixture
        .revalidate(
            "/api/v2/threads?page_token=invalid",
            &token,
            &HeaderValue::from_static("*"),
        )
        .await;
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn library_writes_rotate_both_validators() {
    let fixture = Fixture::start().await.expect("Postgres fixture");
    let token = fixture.token("reader-one", "valid", STORED_EPOCH);
    let mut tags = Vec::new();
    for uri in [THREADS, GRAPH] {
        let (_, headers, _) = fixture.get_raw(uri, Some(&token)).await;
        tags.push((uri, headers[header::ETAG].clone()));
    }
    for sql in [
        "INSERT INTO events (user_id, type, die_after, timestamp) VALUES (1, 'rate', 6, NOW())",
        "UPDATE issues SET status = 'read' WHERE id = 600",
        "INSERT INTO events (user_id, type, die_after, timestamp) VALUES (1, 'snooze', 6, NOW())",
        "UPDATE threads SET queue_position = 9 WHERE id = 60",
        "INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at) VALUES (900, 1, 'Order', NOW(), NOW())",
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at) VALUES (900, 100, 1, NOW())",
        "UPDATE custom_cbl_lists SET name = 'Edited' WHERE id = 900",
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, total_issues, reading_progress, status, is_blocked)
         VALUES (80, 1, 'Import', 1, 8, 1, '0%', 'active', false);
         INSERT INTO issues (id, thread_id, position, status, issue_number, created_at) VALUES (800, 80, 1, 'unread', '1', NOW())",
        "INSERT INTO thread_manual_credits (thread_id, name, position) VALUES (10, 'Writer', 0)",
        "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES (900, 'comicvine', 'series', '7634-series', '{}', NOW(), NOW())",
        "INSERT INTO series_publication_status (thread_id, external_identity_id, match_state) VALUES (10, 900, 'none')",
        "UPDATE series_publication_status SET next_issue_number = '3' WHERE thread_id = 10",
        "DELETE FROM series_publication_status WHERE thread_id = 10",
    ] {
        fixture.write(sql).await;
        for (uri, tag) in &mut tags {
            let response = fixture.revalidate(uri, &token, tag).await;
            assert_eq!(response.status(), StatusCode::OK, "{uri}: {sql}");
            assert_ne!(response.headers()[header::ETAG], *tag, "{uri}: {sql}");
            *tag = response.headers()[header::ETAG].clone();
        }
    }
}
