//! #7501: the eligible-ids 304 comes from the cheap pool version, and every
//! writer the Roll pool depends on rotates the validator.
use super::{Fixture, STORED_EPOCH};
use crate::{
    db,
    roll_resources::{eligible_statements_issued, pool_version::pool_version_statements_issued},
};
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderValue, Request, StatusCode},
    response::Response,
};
use deadpool_postgres::Object;
use serde_json::Value;
use tower::ServiceExt;

const ELIGIBLE: &str = "/api/v2/roll/eligible-issue-ids";

impl Fixture {
    async fn conditional(&self, token: &str, etag: &HeaderValue) -> Response {
        let request = Request::builder()
            .method("GET")
            .uri(ELIGIBLE)
            .header("authorization", format!("Bearer {token}"))
            .header(header::IF_NONE_MATCH, etag)
            .body(Body::empty())
            .unwrap();
        self.app.clone().oneshot(request).await.unwrap()
    }

    /// The current validator and pool version for one reader.
    async fn validator(&self, token: &str) -> (HeaderValue, i64) {
        let (status, headers, body) = self.get_raw(ELIGIBLE, Some(token)).await;
        assert_eq!(status, StatusCode::OK);
        let version = body["pool_version"].as_i64().expect("pool_version in body");
        (headers[header::ETAG].clone(), version)
    }

    async fn write(&self, sql: &str) {
        let connection = db::checkout(&self.state).await.expect("writer connection");
        connection.batch_execute(sql).await.expect(sql);
        drop(Object::take(connection));
    }
}

async fn body_version(response: Response) -> i64 {
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    body["pool_version"].as_i64().expect("pool_version in body")
}

#[tokio::test]
async fn an_unchanged_pool_answers_304_without_the_eligibility_query() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let (etag, _) = fixture.validator(&token).await;

    let eligible_before = eligible_statements_issued();
    let version_before = pool_version_statements_issued();
    let started = std::time::Instant::now();
    let response = fixture.conditional(&token, &etag).await;
    let elapsed = started.elapsed();
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(response.headers()[header::ETAG], etag);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-cache"
    );
    assert_eq!(response.headers()[header::VARY], "Authorization, Cookie");
    assert!(to_bytes(response.into_body(), 4096)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        eligible_statements_issued(),
        eligible_before,
        "the 304 path never runs the eligibility statement"
    );
    assert_eq!(
        pool_version_statements_issued(),
        version_before + 1,
        "the 304 path runs exactly one small version statement"
    );
    eprintln!("#7501 conditional eligible-ids 304 took {elapsed:?}");

    // A revoked credential with a matching validator still gets 401, not 304.
    let revoked = fixture.token("reader-one", "revoked-jti", STORED_EPOCH);
    let response = fixture.conditional(&revoked, &etag).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
}

#[tokio::test]
async fn snapshot_payload_measurement_is_stable_and_304_has_no_snapshot_cost() {
    let fixture = Fixture::start().await.expect("Postgres fixture");
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let ((etag, _), first) = db::snapshot_cost::measure(fixture.validator(&token)).await;
    let (_, second) = db::snapshot_cost::measure(fixture.validator(&token)).await;
    assert_eq!(first.queries, 1);
    assert!(first.result_bytes > 0);
    assert_eq!(first, second);

    let (cached, cheap) = db::snapshot_cost::measure(fixture.conditional(&token, &etag)).await;
    assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(cheap.queries, 0);
    assert_eq!(cheap.result_bytes, 0);
}

#[tokio::test]
async fn every_pool_writer_rotates_the_validator() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let writers: &[(&str, &str)] = &[
        (
            "rating",
            "INSERT INTO events (user_id, type, die_after, timestamp)
             VALUES (1, 'rate', 6, '2026-12-01 09:00:00+00')",
        ),
        (
            "snooze",
            "INSERT INTO events (user_id, type, die_after, timestamp)
             VALUES (1, 'snooze', 6, '2026-12-01 10:00:00+00')",
        ),
        (
            "unsnooze",
            "INSERT INTO events (user_id, type, die_after, timestamp)
             VALUES (1, 'unsnooze', 6, '2026-12-01 11:00:00+00')",
        ),
        (
            "queue move",
            "UPDATE threads SET queue_position = 9 WHERE id = 60",
        ),
        ("mark read", "UPDATE issues SET status = 'read' WHERE id = 600"),
        (
            "filter change",
            "INSERT INTO roll_tag_filters (user_id) VALUES (1)",
        ),
        (
            "personal tag",
            "INSERT INTO tags (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES (901, 'Mine', 'mine', 'private', 1, 'red', NOW(), NOW())",
        ),
        (
            "tag on a thread",
            "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
             VALUES (901, NOW(), NULL, 10, NULL)",
        ),
        (
            "filter tag change",
            "INSERT INTO roll_tag_filter_tags (user_id, tag_id, mode) VALUES (1, 901, 'include') \
             ON CONFLICT DO NOTHING; \
             UPDATE roll_tag_filters SET updated_at = now() WHERE user_id = 1",
        ),
        (
            "reading-list change",
            "INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at)
             VALUES (900, 1, 'Event order', NOW(), NOW())",
        ),
        (
            "reading-list entry",
            "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
             VALUES (900, 100, 1, NOW())",
        ),
        (
            "dependency",
            "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin, provenance)
             VALUES (NOW(), 100, 200, 'reader', 'reader approved')",
        ),
        (
            "shared catalog",
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'series', '7501-catalog', '{}', NOW(), NOW())",
        ),
        (
            "shared tag",
            "INSERT INTO tags (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES (902, 'Shared', 'shared', 'global', NULL, 'red', NOW(), NOW())",
        ),
        (
            "shared tag on a thread",
            "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
             VALUES (902, NOW(), 100, NULL, NULL)",
        ),
    ];
    for (writer, sql) in writers {
        let (etag, version) = fixture.validator(&token).await;
        fixture.write(sql).await;
        let response = fixture.conditional(&token, &etag).await;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "{writer} must rotate the validator"
        );
        assert_ne!(response.headers()[header::ETAG], etag, "{writer}");
        assert!(
            body_version(response).await > version,
            "{writer} must raise the pool version"
        );
    }
}

#[tokio::test]
async fn writes_that_cannot_change_the_pool_keep_the_validator() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let unchanged: &[(&str, &str)] = &[
        (
            "a roll offer",
            "INSERT INTO events (user_id, type, selected_thread_id, die, result, issue_id, issue_number, timestamp)
             VALUES (1, 'roll', 10, 4, 1, 100, '1', NOW())",
        ),
        ("an update that changes nothing", "UPDATE threads SET title = title WHERE id = 10"),
        (
            "another reader's write",
            "UPDATE threads SET queue_position = 3 WHERE id = 110;
             INSERT INTO events (user_id, type, die_after, timestamp)
             VALUES (2, 'rate', 20, NOW())",
        ),
    ];
    for (writer, sql) in unchanged {
        let (etag, _) = fixture.validator(&token).await;
        fixture.write(sql).await;
        let response = fixture.conditional(&token, &etag).await;
        assert_eq!(
            response.status(),
            StatusCode::NOT_MODIFIED,
            "{writer} must keep the validator"
        );
    }
}

#[tokio::test]
async fn one_transaction_bumps_a_reader_once_and_a_deleted_reader_cascades() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let (_, before) = fixture.validator(&token).await;
    fixture
        .write(
            "BEGIN;
             UPDATE issues SET status = 'read' WHERE thread_id IN (10, 20, 30);
             UPDATE threads SET queue_position = queue_position + 10 WHERE user_id = 1;
             INSERT INTO events (user_id, type, die_after, timestamp)
             VALUES (1, 'rate', 6, NOW());
             COMMIT;",
        )
        .await;
    let (_, after) = fixture.validator(&token).await;
    assert_eq!(
        after,
        before + 1,
        "a bulk transaction bumps the reader once"
    );

    // Deleting a reader cascades their events, whose trigger finds no user row
    // and bumps nothing, and the cascade removes their version row.
    fixture
        .write(
            "INSERT INTO events (user_id, type, die_after, timestamp)
             VALUES (3, 'rate', 6, NOW())",
        )
        .await;
    fixture.write("DELETE FROM users WHERE id = 3").await;
    let connection = db::checkout(&fixture.state).await.expect("read connection");
    let remaining: i64 = connection
        .query_one(
            "SELECT count(*) FROM roll_pool_versions WHERE user_id = 3",
            &[],
        )
        .await
        .expect("version rows")
        .get(0);
    drop(Object::take(connection));
    assert_eq!(remaining, 0);
}

#[tokio::test]
async fn the_helper_matches_the_body_version() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    fixture
        .write("UPDATE threads SET queue_position = 8 WHERE id = 50")
        .await;
    let (_, body) = fixture.validator(&token).await;
    let connection = db::checkout(&fixture.state)
        .await
        .expect("helper connection");
    let helper = crate::roll_resources::pool_version::roll_pool_version(&connection, 1)
        .await
        .expect("helper version");
    drop(Object::take(connection));
    assert_eq!(helper, body);
    assert!(helper > 0);
}
