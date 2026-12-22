//! #7634: `GET /api/v2/threads` answers 304 from the cheap library version
//! before running the list or snapshot query, and every result-changing writer
//! rotates the validator.
use super::*;
use crate::{db, test_support};
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, HeaderValue, Request, StatusCode},
    Router,
};
use deadpool_postgres::Object;
use serde_json::Value;
use tower::ServiceExt;

thread_local! {
    /// Test-local count of list page statements, so parallel tests do not see
    /// each other's reads when they assert a 304 skipped the page query.
    static LIST_STATEMENTS_ISSUED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Record one list page statement on the current test thread.
pub(super) fn record_list_statement() {
    LIST_STATEMENTS_ISSUED.with(|count| count.set(count.get() + 1));
}

/// Number of list page statements recorded on the current test thread.
fn list_statements_issued() -> u64 {
    LIST_STATEMENTS_ISSUED.with(|count| count.get())
}

const STORED_EPOCH: i64 = 1_767_225_600;

/// Two readers with disjoint libraries; the second reader proves the version is
/// owner-scoped. The catalog identity and empty Reading List are baseline data
/// for the publication and import writers.
const SEED_ROWS: &str = r#"
    INSERT INTO users (id, username, password_changed_at) VALUES
        (1, 'reader-one', to_timestamp({STORED_EPOCH})),
        (2, 'reader-two', to_timestamp({STORED_EPOCH}));
    INSERT INTO revoked_tokens (user_id, jti, expires_at)
        VALUES (1, 'revoked-jti', NOW() + interval '1 day');
    INSERT INTO threads
        (id, user_id, title, issues_remaining, queue_position,
         total_issues, reading_progress, status, is_blocked)
    VALUES
        (10, 1, 'Saga', 2, 1, 2, '0%', 'active', false),
        (20, 1, 'Watchmen', 1, 2, 1, '0%', 'active', false),
        (110, 2, 'Bone', 1, 1, 1, '0%', 'active', false);
    INSERT INTO issues
        (id, thread_id, position, status, issue_number, created_at)
    VALUES
        (100, 10, 1, 'unread', '1', NOW()),
        (101, 10, 2, 'unread', '2', NOW()),
        (200, 20, 1, 'unread', '1', NOW()),
        (1100, 110, 1, 'unread', '1', NOW());
    UPDATE threads SET next_unread_issue_id = id * 10;
    INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at)
        VALUES (900, 1, 'Reading List', NOW(), NOW());
    INSERT INTO external_identities
        (provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES ('comicvine', 'series', '7634-series', '{}', NOW(), NOW());
"#;

struct Fixture {
    state: Arc<AppState>,
    app: Router,
    /// Serializes this test with every other canonical-schema test.
    _db: tokio::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    async fn start() -> Self {
        let state = test_support::test_state(2)
            .await
            .expect("disposable database state");
        let guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("seed connection");
        connection
            .batch_execute(&SEED_ROWS.replace("{STORED_EPOCH}", &STORED_EPOCH.to_string()))
            .await
            .expect("seed canonical rows");
        drop(Object::take(connection));
        let app = crate::router(state.clone());
        Self {
            state,
            app,
            _db: guard,
        }
    }

    fn token(&self, username: &str, jti: &str) -> String {
        let claims = crate::auth::dto::Claims::access(username, jti, STORED_EPOCH, 15);
        jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(test_support::TEST_JWT_SECRET.as_bytes())
                .expect("signing key"),
        )
        .expect("signed access token")
    }

    async fn request(
        &self,
        uri: &str,
        token: Option<&str>,
        etag: Option<&HeaderValue>,
    ) -> (StatusCode, HeaderMap, Value) {
        let mut builder = Request::builder().method("GET").uri(uri);
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        if let Some(etag) = etag {
            builder = builder.header(header::IF_NONE_MATCH, etag);
        }
        let response = self
            .app
            .clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, headers, body)
    }

    async fn etag(&self, uri: &str, token: &str) -> HeaderValue {
        let (status, headers, _) = self.request(uri, Some(token), None).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        headers[header::ETAG].clone()
    }

    async fn write(&self, sql: &str) {
        let connection = db::checkout(&self.state).await.expect("writer connection");
        connection.batch_execute(sql).await.expect(sql);
        drop(Object::take(connection));
    }
}

const THREADS: &str = "/api/v2/threads";

#[tokio::test]
async fn an_unchanged_library_answers_304_without_the_list_or_snapshot_query() {
    let fixture = Fixture::start().await;
    let token = fixture.token("reader-one", "reader-one-jti");
    let etag = fixture.etag(THREADS, &token).await;

    let list_before = list_statements_issued();
    let snapshot_before = crate::option_inputs::timing::snapshot_statements_issued();
    let version_before =
        crate::roll_resources::pool_version::pool_version_statements_issued();
    let started = std::time::Instant::now();
    let (status, headers, body) = fixture.request(THREADS, Some(&token), Some(&etag)).await;
    let elapsed = started.elapsed();
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert_eq!(headers[header::ETAG], etag);
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-cache");
    assert_eq!(headers[header::VARY], "Authorization, Cookie");
    assert!(body.is_null());
    assert_eq!(
        list_statements_issued(),
        list_before,
        "the 304 path never runs the list statement"
    );
    assert_eq!(
        crate::option_inputs::timing::snapshot_statements_issued(),
        snapshot_before,
        "the 304 path never loads the Reading List snapshot"
    );
    assert_eq!(
        crate::roll_resources::pool_version::pool_version_statements_issued(),
        version_before + 1,
        "the 304 path runs exactly one small version statement"
    );
    eprintln!("#7634 conditional threads 304 took {elapsed:?}");

    // A revoked credential with a matching validator still gets 401.
    let revoked = fixture.token("reader-one", "revoked-jti");
    let (status, headers, _) = fixture.request(THREADS, Some(&revoked), Some(&etag)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
}

#[tokio::test]
async fn every_result_changing_writer_rotates_the_validator() {
    let fixture = Fixture::start().await;
    let token = fixture.token("reader-one", "reader-one-jti");
    let writers: &[(&str, &str)] = &[
        (
            "rating",
            "INSERT INTO events (user_id, type, die_after, timestamp)
             VALUES (1, 'rate', 6, NOW())",
        ),
        ("read", "UPDATE issues SET status = 'read' WHERE id = 100"),
        (
            "snooze",
            "INSERT INTO events (user_id, type, die_after, timestamp)
             VALUES (1, 'snooze', 6, NOW())",
        ),
        (
            "reorder",
            "UPDATE threads SET queue_position = 9 WHERE id = 10",
        ),
        (
            "Reading List edit",
            "UPDATE custom_cbl_lists SET name = 'Renamed', updated_at = NOW() WHERE id = 900",
        ),
        (
            "import",
            "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
             VALUES (900, 101, 1, NOW())",
        ),
        (
            "bulk exclusion provenance",
            "INSERT INTO queue_exclusion_groups
                (user_id, source_kind, source_id, source_name, created_at)
             VALUES (1, 'reading_list', 900, 'Reading List', NOW())",
        ),
        (
            "publication cache",
            "INSERT INTO series_publication_status
                (thread_id, external_identity_id, match_state)
             SELECT 10, id, 'none' FROM external_identities
             WHERE external_id = '7634-series'",
        ),
    ];
    for (writer, sql) in writers {
        let etag = fixture.etag(THREADS, &token).await;
        fixture.write(sql).await;
        let (status, headers, _) = fixture.request(THREADS, Some(&token), Some(&etag)).await;
        assert_eq!(status, StatusCode::OK, "{writer} must rotate the validator");
        assert_ne!(headers[header::ETAG], etag, "{writer}");
    }
}

#[tokio::test]
async fn writes_that_cannot_change_the_page_keep_the_validator() {
    let fixture = Fixture::start().await;
    let token = fixture.token("reader-one", "reader-one-jti");
    let unchanged: &[(&str, &str)] = &[
        (
            "a roll offer",
            "INSERT INTO events
                (user_id, type, selected_thread_id, die, result, issue_id,
                 issue_number, timestamp)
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
        let etag = fixture.etag(THREADS, &token).await;
        fixture.write(sql).await;
        let (status, _, _) = fixture.request(THREADS, Some(&token), Some(&etag)).await;
        assert_eq!(
            status,
            StatusCode::NOT_MODIFIED,
            "{writer} must keep the validator"
        );
    }
}

#[tokio::test]
async fn query_parameters_and_page_cursor_rotate_the_validator() {
    let fixture = Fixture::start().await;
    let token = fixture.token("reader-one", "reader-one-jti");
    let base = fixture.etag(THREADS, &token).await;
    for uri in [
        "/api/v2/threads?page_size=1",
        "/api/v2/threads?sort=title",
        "/api/v2/threads?collection=completed",
        "/api/v2/threads?browse=unmapped",
    ] {
        assert_ne!(fixture.etag(uri, &token).await, base, "{uri}");
        let (status, _, _) = fixture.request(uri, Some(&token), Some(&base)).await;
        assert_eq!(status, StatusCode::OK, "{uri} must not reuse another page");
    }

    let (status, _, body) = fixture
        .request("/api/v2/threads?page_size=1", Some(&token), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let next = body["next_page_token"].as_str().expect("next page token");
    let first_page = fixture.etag("/api/v2/threads?page_size=1", &token).await;
    let second_page = fixture
        .etag(
            &format!("/api/v2/threads?page_size=1&page_token={next}"),
            &token,
        )
        .await;
    assert_ne!(second_page, first_page, "the page cursor is part of the key");
}
