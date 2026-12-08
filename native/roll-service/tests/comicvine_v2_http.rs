#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for the native read-only
//! `/api/v2/comicvine/*` provider routes (#4835, split chunk A: series
//! search, pasted-URL resolve and a volume's issue roster). Every provider
//! call goes through a fake outbound client; nothing here opens a socket.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database, used
//! for the authenticated user) and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use bytes::Bytes;
use comicpile_roll_service::outbound::{
    OutboundError, OutboundFuture, OutboundHttp, OutboundRequest, OutboundResponse,
    RecordingFakeOutbound,
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

/// `(state, bearer token, csrf token, user id, reset guard)`.
type Session = (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup_user(prefix: &str) -> Session {
    setup_user_with(prefix, 2, None).await
}

/// Every test holds the `reset_for_test` guard for its whole body, which
/// also serializes the process-wide `COMICVINE_API_KEY` toggled by `set_key`.
/// `pool_size` above 2 lets lock tests overlap real transactions (a 2-slot
/// pool serialized them, #4631578582).
async fn setup_user_with(
    prefix: &str,
    pool_size: usize,
    outbound: Option<Arc<dyn OutboundHttp>>,
) -> Session {
    let url = test_support::database_url().await;
    let mut app = test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_string()),
            _ => None,
        })
        .unwrap(),
    );
    if let Some(outbound) = outbound {
        app.outbound = outbound;
    }
    let state = Arc::new(app);
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!(
                        "2001:db8::{:x}",
                        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
                    ),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": "correct-horse-battery"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .expect("csrf cookie")
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

async fn register_extra_user(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    register_user(state, &username).await
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap()
}

fn fake(state: &Arc<AppState>) -> &RecordingFakeOutbound {
    state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state uses the recording fake outbound client")
}

/// Queue one canned ComicVine envelope (`status_code: 1`) for the next call.
fn provider_ok(state: &Arc<AppState>, mut payload: Value) {
    payload["status_code"] = json!(1);
    payload["error"] = json!("OK");
    fake(state).push_ok(
        http::StatusCode::OK,
        http::HeaderMap::new(),
        Bytes::from(payload.to_string()),
    );
}

fn provider_throttled(state: &Arc<AppState>, retry_after: &str) {
    let mut headers = http::HeaderMap::new();
    headers.insert("retry-after", retry_after.parse().unwrap());
    fake(state).push_ok(http::StatusCode::TOO_MANY_REQUESTS, headers, Bytes::new());
}

fn set_key(present: bool) {
    if present {
        std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    } else {
        std::env::remove_var("COMICVINE_API_KEY");
    }
}

const ISSUE_URL: &str =
    "/api/v2/comicvine/resolve?input=https%3A%2F%2Fcomicvine.gamespot.com%2Fissue%2F4000-123%2F";
const VOLUME_URL: &str =
    "/api/v2/comicvine/resolve?input=https%3A%2F%2Fcomicvine.gamespot.com%2Fsaga%2F4050-9%2F";
const RESOLVE_FAILED: &str =
    "We couldn't resolve that ComicVine link right now. Check the link or search by title instead.";

#[tokio::test]
async fn every_read_requires_authentication() {
    let (state, _token, _csrf, _user, _guard) = setup_user("cvv2-auth").await;
    for path in [
        "/api/v2/comicvine/resolve?input=x",
        "/api/v2/comicvine/search/series?q=x",
        "/api/v2/comicvine/series/1/issues",
    ] {
        let request = Request::builder()
            .method("GET")
            .uri(path)
            .body(Body::empty())
            .unwrap();
        let (status, body) = send(&state, request).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}: {body:?}");
        assert!(
            fake(&state).calls().is_empty(),
            "{path} reached the provider"
        );
    }
}

#[tokio::test]
async fn malformed_requests_use_the_production_validation_contract() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-validation").await;
    set_key(true);
    let expected = json!({"detail": "Validation failed"});
    let long_q = "q".repeat(201);
    let long_input = "i".repeat(1001);
    for path in [
        "/api/v2/comicvine/search/series".to_owned(),
        "/api/v2/comicvine/search/series?q=".to_owned(),
        format!("/api/v2/comicvine/search/series?q={long_q}"),
        "/api/v2/comicvine/search/series?q=saga&limit=0".to_owned(),
        "/api/v2/comicvine/search/series?q=saga&limit=51".to_owned(),
        "/api/v2/comicvine/search/series?q=saga&offset=-1".to_owned(),
        "/api/v2/comicvine/search/series?q=saga&limit=x".to_owned(),
        "/api/v2/comicvine/search/series?q=saga&limit=5.5".to_owned(),
        "/api/v2/comicvine/resolve".to_owned(),
        "/api/v2/comicvine/resolve?input=".to_owned(),
        format!("/api/v2/comicvine/resolve?input={long_input}"),
        "/api/v2/comicvine/series/abc/issues".to_owned(),
        "/api/v2/comicvine/series/1.5/issues".to_owned(),
    ] {
        let (status, got) = send(&state, get(&path, &token, &csrf)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {got:?}");
        assert_eq!(got, expected, "{path}");
    }
    assert!(
        fake(&state).calls().is_empty(),
        "rejected requests never reach the provider"
    );
    // Lax ints accepted like Pydantic: "5.0" is 5, a blank query skips the provider.
    let (status, got) = send(
        &state,
        get(
            "/api/v2/comicvine/search/series?q=%20&limit=5.0&offset=0",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{got:?}");
    assert_eq!(
        got,
        json!({"query": " ", "results": [], "total_available": 0, "offset": 0, "limit": 5, "has_more": false, "next_offset": null})
    );
    assert!(fake(&state).calls().is_empty());
}

#[tokio::test]
async fn reads_without_a_provider_key_answer_empty_like_python() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-nokey").await;
    set_key(false);
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/search/series?q=saga&limit=5&offset=10",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"query": "saga", "results": [], "total_available": 0, "offset": 10, "limit": 5, "has_more": false, "next_offset": null})
    );
    let (status, body) = send(
        &state,
        get("/api/v2/comicvine/series/9/issues", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"comicvine_volume_id": 9, "series_name": "Volume 9", "issues": []})
    );
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/series/9/issues?series_name=Saga",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["series_name"], "Saga");
    let (status, body) = send(&state, get(ISSUE_URL, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"input": "https://comicvine.gamespot.com/issue/4000-123/", "kind": "issue",
               "validation_error": "ComicVine is not configured on this server, so pasted links cannot be resolved. Search by title instead.",
               "issue": null, "volume": null, "issues": []})
    );
    assert!(fake(&state).calls().is_empty());
}

#[tokio::test]
async fn search_pages_through_the_provider_like_python() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-search").await;
    set_key(true);
    provider_ok(
        &state,
        json!({"number_of_total_results": 25, "results": [
        {"id": 1, "name": "Saga", "publisher": {"name": "Image"}, "start_year": "2012", "count_of_issues": 54,
         "site_detail_url": "https://comicvine.gamespot.com/saga/4050-1/", "image": {"medium_url": "m.jpg", "small_url": "s.jpg"}},
        {"id": "bad", "name": "skipped"}]}),
    );
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/search/series?q=saga%20the&limit=10&offset=0",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({"query": "saga the", "total_available": 25, "offset": 0, "limit": 10,
               "has_more": true, "next_offset": 1, "results": [
            {"comicvine_volume_id": 1, "name": "Saga", "publisher": "Image", "start_year": 2012,
             "issue_count": 54, "site_detail_url": "https://comicvine.gamespot.com/saga/4050-1/", "image_url": "m.jpg"}]})
    );
    let call = fake(&state).calls().last().unwrap().clone();
    assert!(
        call.path.starts_with("/api/search/?")
            && call.path.contains("query=saga+the")
            && call.path.contains("resources=volume")
            && call.path.contains("limit=10")
            && call.path.contains("page=1"),
        "{}",
        call.path
    );

    // offset 20 with limit 10 asks for provider page 3; without a provider
    // total the loaded count is the total.
    provider_ok(&state, json!({"results": [{"id": 2, "name": "Saga 2"}]}));
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/search/series?q=saga&limit=10&offset=20",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        (
            &body["total_available"],
            &body["has_more"],
            &body["next_offset"]
        ),
        (&json!(1), &json!(false), &Value::Null)
    );
    assert!(fake(&state).calls().last().unwrap().path.contains("page=3"));

    // A payload whose `results` is not a list is an empty page with total 0,
    // even when the provider reports a total.
    provider_ok(
        &state,
        json!({"number_of_total_results": 40, "results": {"id": 1}}),
    );
    let (status, body) = send(
        &state,
        get("/api/v2/comicvine/search/series?q=odd", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({"query": "odd", "results": [], "total_available": 0, "offset": 0, "limit": 10, "has_more": false, "next_offset": null})
    );
}

/// The largest accepted offset must not overflow the provider page or the
/// next offset (#4636390843): Python's unbounded ints give page 2^31 and
/// next_offset 2^31.
#[tokio::test]
async fn search_paging_at_the_accepted_offset_bound_does_not_overflow() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-search-bound").await;
    set_key(true);
    provider_ok(
        &state,
        json!({"number_of_total_results": 2_147_483_649_i64, "results": [{"id": 1, "name": "Saga"}]}),
    );
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/search/series?q=saga&limit=1&offset=2147483647",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["offset"], json!(2_147_483_647_i64));
    assert_eq!(body["has_more"], json!(true));
    assert_eq!(body["next_offset"], json!(2_147_483_648_i64));
    let path = fake(&state).calls().last().unwrap().path.clone();
    assert!(path.contains("page=2147483648"), "{path}");
    // One past the bound is a validation error, never a wrapped page.
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/search/series?q=saga&limit=1&offset=2147483648",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
}

/// Python lets provider errors escape `search_comicvine_series` to the global
/// exception handler: a generic 500 `{"detail": "Internal server error"}`.
#[tokio::test]
async fn search_provider_failures_use_the_python_error_envelope() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-search-fail").await;
    set_key(true);
    // No canned response: the fake fails closed like an unreachable network.
    let (status, body) = send(
        &state,
        get("/api/v2/comicvine/search/series?q=down", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body:?}");
    assert_eq!(body, json!({"detail": "Internal server error"}));
}

#[tokio::test]
async fn browser_provider_calls_are_cached_and_honor_throttle_cooldowns() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-limits").await;
    set_key(true);
    provider_ok(
        &state,
        json!({"number_of_total_results": 1, "results": [{"id": 1, "name": "Saga"}]}),
    );
    let search = "/api/v2/comicvine/search/series?q=saga&limit=10&offset=0";
    for _ in 0..3 {
        let (status, body) = send(&state, get(search, &token, &csrf)).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_eq!(body["results"][0]["name"], "Saga");
    }
    assert_eq!(
        fake(&state).calls().len(),
        1,
        "repeat searches reuse the cached payload"
    );

    // A 429 starts a cooldown on the bucket: later distinct searches do not
    // reach ComicVine until the requested wait has passed, while the cached
    // search keeps answering.
    provider_throttled(&state, "120");
    let (status, _) = send(
        &state,
        get("/api/v2/comicvine/search/series?q=one", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let calls = fake(&state).calls().len();
    for q in ["two", "three"] {
        let (status, _) = send(
            &state,
            get(
                &format!("/api/v2/comicvine/search/series?q={q}"),
                &token,
                &csrf,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    }
    let (status, body) = send(&state, get(search, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["results"][0]["name"], "Saga");
    assert_eq!(
        fake(&state).calls().len(),
        calls,
        "cooldown blocks provider calls"
    );
    // The cooldown is per endpoint bucket: roster pages still reach ComicVine.
    provider_ok(
        &state,
        json!({"number_of_total_results": 1, "results": [{"id": 5, "issue_number": "1"}]}),
    );
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/series/9/issues?series_name=Saga",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["issues"][0]["comicvine_issue_id"], 5);
    assert_eq!(fake(&state).calls().len(), calls + 1);
}

/// Python `ComicVineClient` throttle statuses (#4637589533): HTTP 420 is a
/// throttle like 429 (a header-less one still cools the bucket down), while
/// 403 is a plain provider error that records no cooldown.
#[tokio::test]
async fn http_420_cools_the_bucket_down_but_403_does_not() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-420").await;
    set_key(true);
    fake(&state).push_ok(
        http::StatusCode::FORBIDDEN,
        http::HeaderMap::new(),
        Bytes::new(),
    );
    let (status, _) = send(
        &state,
        get("/api/v2/comicvine/search/series?q=forbidden", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    provider_ok(&state, json!({"results": [{"id": 3, "name": "After 403"}]}));
    let (status, body) = send(
        &state,
        get("/api/v2/comicvine/search/series?q=after", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "a 403 must not start a cooldown");
    assert_eq!(body["results"][0]["name"], "After 403");

    fake(&state).push_ok(
        http::StatusCode::from_u16(420).unwrap(),
        http::HeaderMap::new(),
        Bytes::new(),
    );
    let (status, _) = send(
        &state,
        get("/api/v2/comicvine/search/series?q=slow", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let calls = fake(&state).calls().len();
    let (status, _) = send(
        &state,
        get("/api/v2/comicvine/search/series?q=blocked", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        fake(&state).calls().len(),
        calls,
        "a header-less 420 cools the search bucket down"
    );
}

#[tokio::test]
async fn resolve_classifies_input_and_resolves_issue_links() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-resolve").await;
    set_key(true);
    provider_ok(
        &state,
        json!({"results": {"id": 123, "name": "Pilot", "issue_number": null, "volume": {"id": 9, "name": "Saga"},
        "cover_date": "2012-03-01", "store_date": "", "image": {"small_url": "s.jpg"},
        "site_detail_url": "https://comicvine.gamespot.com/x/4000-123/"}}),
    );
    let (status, body) = send(&state, get(ISSUE_URL, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({"input": "https://comicvine.gamespot.com/issue/4000-123/", "kind": "issue",
               "validation_error": null, "volume": null, "issues": [],
               "issue": {"comicvine_issue_id": 123, "series_name": "Saga", "volume_id": 9,
                         "issue_number": null, "name": "Pilot", "cover_date": "2012-03-01",
                         "store_date": null, "image_url": "s.jpg",
                         "site_detail_url": "https://comicvine.gamespot.com/x/4000-123/"}})
    );
    let call = fake(&state).calls().last().unwrap().clone();
    assert!(
        call.path.starts_with("/api/issue/4000-123/?")
            && call.path.contains("field_list=id,name,issue_number"),
        "{}",
        call.path
    );

    for (input, kind, error) in [
        (
            "https%3A%2F%2Fexample.com%2Fissue%2F4000-1",
            "search",
            Some("That doesn't look like a ComicVine issue or volume URL. Paste a comicvine.gamespot.com link or search by title instead."),
        ),
        ("batman", "search", None),
        ("%20%20", "search", None),
    ] {
        let (status, body) = send(
            &state,
            get(&format!("/api/v2/comicvine/resolve?input={input}"), &token, &csrf),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{input}: {body:?}");
        assert_eq!(body["kind"], kind, "{input}");
        assert_eq!(body["validation_error"].as_str(), error, "{input}");
        assert_eq!(body["issue"], Value::Null);
    }

    // Provider failure, or an issue payload whose `results` is not an
    // object, keeps 200 with the retry message.
    let failing_issue =
        "/api/v2/comicvine/resolve?input=https%3A%2F%2Fcomicvine.gamespot.com%2Fissue%2F4000-5%2F";
    let (status, body) = send(&state, get(failing_issue, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&body["kind"], &body["validation_error"], &body["issue"]),
        (&json!("issue"), &json!(RESOLVE_FAILED), &Value::Null)
    );
    provider_ok(&state, json!({"results": []}));
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/resolve?input=https%3A%2F%2Fcomicvine.gamespot.com%2Fissue%2F4000-6%2F",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["validation_error"], RESOLVE_FAILED);
}

#[tokio::test]
async fn resolve_volume_links_return_the_volume_and_its_roster() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-resolve-volume").await;
    set_key(true);
    provider_ok(
        &state,
        json!({"results": {"id": 9, "name": "Saga", "publisher": {"name": "Image"}, "start_year": "2012",
        "count_of_issues": 2, "site_detail_url": "", "image": {"medium_url": "", "super_url": "super.jpg"}}}),
    );
    provider_ok(
        &state,
        json!({"number_of_total_results": 2, "results": [
            {"id": 51, "issue_number": "1", "name": "", "volume": {"id": 9}},
            {"id": 52, "issue_number": null, "image": {"small_url": "", "thumb_url": "t.jpg"}, "volume": {"id": 9}}]}),
    );
    let (status, body) = send(&state, get(VOLUME_URL, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({"input": "https://comicvine.gamespot.com/saga/4050-9/", "kind": "volume",
               "validation_error": null, "issue": null,
               "volume": {"comicvine_volume_id": 9, "name": "Saga", "publisher": "Image", "start_year": 2012,
                          "issue_count": 2, "site_detail_url": null, "image_url": "super.jpg"},
               "issues": [
                   {"comicvine_issue_id": 51, "issue_number": "1", "name": "", "cover_date": null,
                    "store_date": null, "image_url": null, "site_detail_url": null},
                   {"comicvine_issue_id": 52, "issue_number": null, "name": null, "cover_date": null,
                    "store_date": null, "image_url": "t.jpg", "site_detail_url": null}]})
    );
    let paths: Vec<String> = fake(&state)
        .calls()
        .iter()
        .map(|c| c.path.clone())
        .collect();
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert!(paths[0].starts_with("/api/volume/4050-9/?"), "{paths:?}");
    assert!(
        paths[1].starts_with("/api/issues/?") && paths[1].contains("filter=volume:9"),
        "{paths:?}"
    );

    // A blank volume name fails the resolve (no roster fetch).
    fake(&state).clear();
    provider_ok(&state, json!({"results": {"id": 10, "name": "  "}}));
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/resolve?input=comicvine.gamespot.com%2Fx%2F4050-10",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&body["kind"], &body["validation_error"], &body["volume"]),
        (&json!("volume"), &json!(RESOLVE_FAILED), &Value::Null)
    );
    assert_eq!(fake(&state).calls().len(), 1);
}

#[tokio::test]
async fn series_issues_read_the_roster_and_volume_name() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-series").await;
    set_key(true);
    provider_ok(
        &state,
        json!({"number_of_total_results": 2, "results": [
        {"id": 5, "issue_number": "1", "name": "One", "cover_date": "2012-03-01", "image": {"small_url": "s.jpg"},
         "site_detail_url": "https://comicvine.gamespot.com/i/4000-5/", "volume": {"id": 9}},
        {"id": 6, "issue_number": null, "volume": {"id": 9}}]}),
    );
    provider_ok(&state, json!({"results": {"id": 9, "name": "Saga"}}));
    let (status, body) = send(
        &state,
        get("/api/v2/comicvine/series/9/issues", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({"comicvine_volume_id": 9, "series_name": "Saga", "issues": [
            {"comicvine_issue_id": 5, "issue_number": "1", "name": "One", "cover_date": "2012-03-01",
             "store_date": null, "image_url": "s.jpg", "site_detail_url": "https://comicvine.gamespot.com/i/4000-5/"},
            {"comicvine_issue_id": 6, "issue_number": null, "name": null, "cover_date": null,
             "store_date": null, "image_url": null, "site_detail_url": null}]})
    );

    // Each read degrades independently: a failed roster keeps the name, a
    // failed volume read keeps the roster under the generic label.
    fake(&state).clear();
    provider_ok(
        &state,
        json!({"error": "bad", "number_of_total_results": 1}),
    );
    provider_ok(&state, json!({"results": {"id": 10, "name": "Ten"}}));
    let (status, body) = send(
        &state,
        get("/api/v2/comicvine/series/10/issues", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({"comicvine_volume_id": 10, "series_name": "Ten", "issues": []})
    );
    provider_ok(
        &state,
        json!({"number_of_total_results": 1, "results": [{"id": 7, "issue_number": 3, "volume": {"id": 11}}]}),
    );
    let (status, body) = send(
        &state,
        get("/api/v2/comicvine/series/11/issues", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["series_name"], "Volume 11");
    assert_eq!(body["issues"][0]["issue_number"], "3");
}

fn roster_page(volume: i32, first_id: i32, count: i32, total: Option<i32>) -> Value {
    let results: Vec<Value> = (first_id..first_id + count)
        .map(|id| json!({"id": id, "issue_number": id.to_string(), "volume": {"id": volume}}))
        .collect();
    let mut page = json!({ "results": results });
    if let Some(total) = total {
        page["number_of_total_results"] = json!(total);
    }
    page
}

#[tokio::test]
async fn rosters_beyond_one_thousand_rows_are_fetched_completely() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-roster").await;
    set_key(true);
    // 1250 rows with a reported total: 13 pages, not 10.
    for page in 0..13 {
        let count = if page == 12 { 50 } else { 100 };
        provider_ok(&state, roster_page(77, page * 100 + 1, count, Some(1250)));
    }
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/series/77/issues?series_name=Big",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["issues"].as_array().unwrap().len(), 1250);
    // Omitted total: walk forward until a short page.
    provider_ok(&state, roster_page(78, 1, 100, None));
    provider_ok(&state, roster_page(78, 101, 30, None));
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/series/78/issues?series_name=NoTotal",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["issues"].as_array().unwrap().len(), 130);
    let offsets: Vec<String> = fake(&state)
        .calls()
        .iter()
        .rev()
        .take(2)
        .map(|c| {
            c.path
                .split("offset=")
                .nth(1)
                .unwrap()
                .split('&')
                .next()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(offsets, ["100", "0"]);
}

/// Order-independent fake ComicVine: `/issues` pages are synthesized from the
/// request's `offset`, so concurrent page fetches cannot receive each other's
/// payloads. Every response yields to the scheduler once before resolving,
/// and the fake records the peak number of page requests in flight.
struct PagedComicVine {
    volume: i32,
    total: usize,
    /// Offset whose page is returned without a `results` list.
    malformed_offset: Option<usize>,
    in_flight: Arc<AtomicUsize>,
    peak: AtomicUsize,
    offsets: std::sync::Mutex<Vec<usize>>,
}

impl PagedComicVine {
    fn new(volume: i32, total: usize, malformed_offset: Option<usize>) -> Arc<Self> {
        Arc::new(Self {
            volume,
            total,
            malformed_offset,
            in_flight: Arc::new(AtomicUsize::new(0)),
            peak: AtomicUsize::new(0),
            offsets: std::sync::Mutex::new(Vec::new()),
        })
    }

    fn payload(&self, path: &str) -> Value {
        if path.starts_with(&format!("/api/volume/4050-{}/?", self.volume)) {
            return json!({"status_code": 1, "error": "OK", "results": {"id": self.volume, "name": "Paged"}});
        }
        let offset: usize = path
            .split('&')
            .find_map(|part| part.strip_prefix("offset="))
            .unwrap()
            .parse()
            .unwrap();
        self.offsets.lock().unwrap().push(offset);
        if Some(offset) == self.malformed_offset {
            return json!({"status_code": 1, "error": "OK", "number_of_total_results": self.total});
        }
        let end = (offset + 100).min(self.total);
        let results: Vec<Value> = (offset..end)
            .map(|n| json!({"id": 500_000 + n, "issue_number": (n + 1).to_string(), "volume": {"id": self.volume}}))
            .collect();
        json!({"status_code": 1, "error": "OK", "number_of_total_results": self.total, "results": results})
    }
}

impl OutboundHttp for PagedComicVine {
    fn send(&self, _host: &str, request: OutboundRequest) -> OutboundFuture {
        let body = self.payload(&request.path).to_string();
        // Only roster pages count toward the fan-out peak; the overlapping
        // volume read is a separate provider call.
        let page = request.path.starts_with("/api/issues/");
        if page {
            let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
        }
        let counter = Arc::clone(&self.in_flight);
        Box::pin(async move {
            tokio::task::yield_now().await;
            if page {
                counter.fetch_sub(1, Ordering::SeqCst);
            }
            Ok::<_, OutboundError>(OutboundResponse {
                status: http::StatusCode::OK,
                headers: http::HeaderMap::new(),
                body: Body::from(body),
            })
        })
    }

    fn is_fake(&self) -> bool {
        true
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

async fn paged_state(prefix: &str, fake: &Arc<PagedComicVine>) -> Session {
    let outbound: Arc<dyn OutboundHttp> = fake.clone();
    setup_user_with(prefix, 2, Some(outbound)).await
}

fn issue_numbers(body: &Value) -> Vec<String> {
    body.as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_number"].as_str().unwrap().to_owned())
        .collect()
}

/// Python `fetch_volume_issues` fetches the first page alone, then the
/// remaining fixed offsets four at a time. A 1,250-row roster is 13 pages: the
/// 12 remaining pages must overlap (peak 4 in flight, never more), and the
/// rows must come back complete and in offset order on both roster readers
/// (series issues and volume resolve).
#[tokio::test]
async fn roster_pages_are_fetched_four_at_a_time_in_offset_order() {
    let paged = PagedComicVine::new(77, 1250, None);
    let (state, token, csrf, _user, _guard) = paged_state("cvv2-fanout", &paged).await;
    set_key(true);
    let expected: Vec<String> = (1..=1250).map(|n| n.to_string()).collect();
    let (status, body) = send(
        &state,
        get("/api/v2/comicvine/series/77/issues", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["series_name"], "Paged");
    assert_eq!(
        issue_numbers(&body["issues"]),
        expected,
        "pages are assembled in offset order"
    );
    assert_eq!(
        paged.peak.load(Ordering::SeqCst),
        4,
        "remaining pages are fetched concurrently, at most four at a time"
    );
    let mut offsets = paged.offsets.lock().unwrap().clone();
    assert_eq!(offsets[0], 0, "the first page is fetched alone first");
    offsets.sort_unstable();
    assert_eq!(offsets, (0..13).map(|page| page * 100).collect::<Vec<_>>());

    // The volume resolve reads the same roster (served from the cache here,
    // so no further page requests).
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/resolve?input=https%3A%2F%2Fcomicvine.gamespot.com%2Fx%2F4050-77%2F",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["volume"]["name"], "Paged");
    assert_eq!(issue_numbers(&body["issues"]), expected);
    assert_eq!(paged.offsets.lock().unwrap().len(), 13);
}

/// Python `_fetch_volume_issue_page` raises on a page without a `results`
/// list. A malformed later page fails the whole roster rather than
/// truncating it (#4635551195): the browse route degrades to an empty roster
/// (Python catches the error there) instead of answering the first 100 rows.
#[tokio::test]
async fn malformed_roster_pages_fail_the_roster_instead_of_truncating_it() {
    let paged = PagedComicVine::new(88, 200, Some(100));
    let (state, token, csrf, _user, _guard) = paged_state("cvv2-malformed", &paged).await;
    set_key(true);
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/series/88/issues?series_name=Named",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["series_name"], "Named");
    assert_eq!(body["issues"], json!([]));
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/resolve?input=https%3A%2F%2Fcomicvine.gamespot.com%2Fx%2F4050-88%2F",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["volume"]["name"], "Paged");
    assert_eq!(body["issues"], json!([]));
}

// ---------------------------------------------------------------------------
// Chunk B: owner-scoped identity and correction reads.
// ---------------------------------------------------------------------------

type Conn = deadpool_postgres::Object;

async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, total_issues, queue_position, \
         status, user_id) VALUES ($1, 1, 1, 1, 'active', $2) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, 'unread', NOW(), $3) RETURNING id",
        &[&thread_id, &number, &position],
    )
    .await
    .unwrap()
    .get(0)
}

/// Seed one ComicVine identity mapping with a fixed `created_at`.
async fn mapping(
    conn: &Conn,
    issue_id: i32,
    comicvine_id: &str,
    status: &str,
    confidence: Option<f64>,
    created_at: &str,
) -> i32 {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', $1, NULL, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET updated_at = now() RETURNING id",
            &[&comicvine_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
            (issue_id, external_identity_id, status, evidence_source, evidence_json, confidence, \
             created_at, updated_at) \
         VALUES ($1, $2, $3, 'seed', '{}'::json, $4, $5::text::timestamptz, now())",
        &[&issue_id, &identity, &status, &confidence, &created_at],
    )
    .await
    .unwrap();
    identity
}

async fn correction(
    conn: &Conn,
    issue_id: i32,
    user_id: i32,
    field: &str,
    created_at: &str,
    reverted: bool,
) -> i32 {
    // `name` rows carry no provider value; others echo the field name.
    let provider_value = (field != "name").then_some(field);
    let canonical = field.to_uppercase();
    conn.query_one(
        "INSERT INTO issue_metadata_corrections \
            (issue_id, field_name, provider_value, canonical_value, provenance, created_by, \
             reverted_at, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, 'user_correction', $5, \
                 CASE WHEN $6 THEN now() END, $7::text::timestamptz, now()) RETURNING id",
        &[
            &issue_id,
            &field,
            &provider_value,
            &canonical,
            &user_id,
            &reverted,
            &created_at,
        ],
    )
    .await
    .unwrap()
    .get(0)
}

#[tokio::test]
async fn identity_state_reads_seeded_mappings_like_python() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-identity-read").await;
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Saga").await;
    let i = issue(&conn, t, "1", 1).await;
    let path = format!("/api/v2/comicvine/issues/{i}/identity");

    let (status, body) = send(&state, get(&path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({"issue_id": i, "thread_id": t, "thread_title": "Saga",
               "has_confirmed_identity": false, "comicvine_issue_id": null,
               "confirmed_mappings": [], "candidate_mappings": [], "has_unresolved": false})
    );

    let low = mapping(
        &conn,
        i,
        "300",
        "candidate",
        Some(0.4),
        "2026-01-02T03:04:05Z",
    )
    .await;
    let confirmed = mapping(
        &conn,
        i,
        "100",
        "confirmed",
        Some(1.0),
        "2026-01-02T03:04:05.123456Z",
    )
    .await;
    let unscored = mapping(&conn, i, "400", "candidate", None, "2026-01-02T03:04:05.5Z").await;
    let high = mapping(
        &conn,
        i,
        "200",
        "candidate",
        Some(0.9),
        "2026-01-02T03:04:05Z",
    )
    .await;
    mapping(&conn, i, "500", "unresolved", None, "2026-01-02T03:04:05Z").await;
    mapping(
        &conn,
        i,
        "600",
        "rejected",
        Some(0.1),
        "2026-01-02T03:04:05Z",
    )
    .await;

    let (status, body) = send(&state, get(&path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    // Confidence DESC NULLS LAST; Pydantic datetime JSON: `Z`, fraction only
    // when present. Rejected rows are not listed and only `unresolved` sets
    // the flag.
    assert_eq!(
        body,
        json!({"issue_id": i, "thread_id": t, "thread_title": "Saga",
               "has_confirmed_identity": true, "comicvine_issue_id": "100",
               "confirmed_mappings": [
                   {"external_identity_id": confirmed, "provider": "comicvine", "comicvine_id": "100",
                    "status": "confirmed", "confidence": 1.0, "evidence_source": "seed",
                    "created_at": "2026-01-02T03:04:05.123456Z"}],
               "candidate_mappings": [
                   {"external_identity_id": high, "provider": "comicvine", "comicvine_id": "200",
                    "status": "candidate", "confidence": 0.9, "evidence_source": "seed",
                    "created_at": "2026-01-02T03:04:05Z"},
                   {"external_identity_id": low, "provider": "comicvine", "comicvine_id": "300",
                    "status": "candidate", "confidence": 0.4, "evidence_source": "seed",
                    "created_at": "2026-01-02T03:04:05Z"},
                   {"external_identity_id": unscored, "provider": "comicvine", "comicvine_id": "400",
                    "status": "candidate", "confidence": null, "evidence_source": "seed",
                    "created_at": "2026-01-02T03:04:05.500000Z"}],
               "has_unresolved": true})
    );
}

#[tokio::test]
async fn corrections_list_reads_active_rows_oldest_first() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-corrections-read").await;
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Saga").await;
    let i = issue(&conn, t, "1", 1).await;
    let other = issue(&conn, t, "2", 2).await;
    let path = format!("/api/v2/comicvine/issues/{i}/metadata:corrections");

    let (status, body) = send(&state, get(&path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body, json!({"issue_id": i, "corrections": []}));

    let later = correction(&conn, i, user_id, "name", "2026-03-01T00:00:00Z", false).await;
    let first = correction(
        &conn,
        i,
        user_id,
        "cover_date",
        "2026-02-01T00:00:00.25Z",
        false,
    )
    .await;
    correction(
        &conn,
        i,
        user_id,
        "store_date",
        "2026-01-01T00:00:00Z",
        true,
    )
    .await;
    correction(&conn, other, user_id, "name", "2026-01-01T00:00:00Z", false).await;

    let (status, body) = send(&state, get(&path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({"issue_id": i, "corrections": [
            {"id": first, "field_name": "cover_date", "provider_value": "cover_date",
             "canonical_value": "COVER_DATE", "provenance": "user_correction",
             "created_by": user_id, "created_at": "2026-02-01T00:00:00.250000Z"},
            {"id": later, "field_name": "name", "provider_value": null,
             "canonical_value": "NAME", "provenance": "user_correction",
             "created_by": user_id, "created_at": "2026-03-01T00:00:00Z"}]})
    );
}

/// Python `get_owned_issue_or_404`: another reader's issue and a missing
/// issue are both `404 {"detail": "Issue <id> not found"}`; nothing leaks.
#[tokio::test]
async fn identity_reads_are_owner_scoped() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-identity-owner").await;
    let (other_token, other_csrf, _other) =
        register_extra_user(&state, "cvv2-identity-other").await;
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Mine").await;
    let i = issue(&conn, t, "1", 1).await;
    mapping(
        &conn,
        i,
        "100",
        "confirmed",
        Some(1.0),
        "2026-01-02T03:04:05Z",
    )
    .await;
    correction(&conn, i, user_id, "name", "2026-01-01T00:00:00Z", false).await;
    for suffix in ["identity", "metadata:corrections"] {
        let path = format!("/api/v2/comicvine/issues/{i}/{suffix}");
        let (status, _) = send(&state, get(&path, &token, &csrf)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        let (status, body) = send(&state, get(&path, &other_token, &other_csrf)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body:?}");
        assert_eq!(body, json!({"detail": format!("Issue {i} not found")}));
        let missing = i + 1000;
        let (status, body) = send(
            &state,
            get(
                &format!("/api/v2/comicvine/issues/{missing}/{suffix}"),
                &token,
                &csrf,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{suffix}: {body:?}");
        assert_eq!(
            body,
            json!({"detail": format!("Issue {missing} not found")})
        );
    }
}

#[tokio::test]
async fn identity_reads_require_auth_and_use_the_validation_contract() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-identity-contract").await;
    for path in [
        "/api/v2/comicvine/issues/1/identity",
        "/api/v2/comicvine/issues/1/metadata:corrections",
    ] {
        let request = Request::builder()
            .method("GET")
            .uri(path)
            .body(Body::empty())
            .unwrap();
        let (status, body) = send(&state, request).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}: {body:?}");
    }
    for path in [
        "/api/v2/comicvine/issues/abc/identity",
        "/api/v2/comicvine/issues/1.5/identity",
        "/api/v2/comicvine/issues/abc/metadata:corrections",
    ] {
        let (status, body) = send(&state, get(path, &token, &csrf)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {body:?}");
        assert_eq!(body, json!({"detail": "Validation failed"}), "{path}");
    }
}

// ---------------------------------------------------------------------------
// Chunk C: identity and correction writes.
// ---------------------------------------------------------------------------

fn call(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

#[tokio::test]
async fn identity_writes_require_authentication_and_csrf() {
    let (state, token, _csrf, _user, _guard) = setup_user("cvv2-write-auth").await;
    for (method, path) in [
        ("DELETE", "/api/v2/comicvine/issues/1/identity"),
        ("POST", "/api/v2/comicvine/issues/1/identity:confirm"),
        ("POST", "/api/v2/comicvine/issues/1/identity:replace"),
        ("POST", "/api/v2/comicvine/issues/1/metadata:correct"),
        ("POST", "/api/v2/comicvine/issues/1/metadata:revert"),
        ("POST", "/api/v2/comicvine/issues/1/metadata:refresh"),
    ] {
        // Unauthenticated, with a matching CSRF pair so only auth can reject.
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("x-csrf-token", "pair")
            .header(header::COOKIE, "csrf_token=pair")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let (status, body) = send(&state, request).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {path}: {body:?}"
        );
        // Authenticated but missing the CSRF pair: 403 before any handler work.
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let (status, body) = send(&state, request).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {body:?}");
    }
    let conn = state.pool.get().await.unwrap();
    let written: i64 = conn
        .query_one(
            "SELECT (SELECT count(*) FROM issue_external_identity_mappings) \
                  + (SELECT count(*) FROM issue_metadata_corrections)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(written, 0, "rejected requests never write");
}

#[tokio::test]
async fn identity_confirm_replace_remove_flow_matches_python() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-identity").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Saga").await;
    let i = issue(&conn, t, "1", 1).await;
    let base = format!("/api/v2/comicvine/issues/{i}");

    // Empty state.
    let (status, body) = send(
        &state,
        call("GET", &format!("{base}/identity"), &token, &csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["issue_id"], i);
    assert_eq!(body["thread_id"], t);
    assert_eq!(body["thread_title"], "Saga");
    assert_eq!(body["has_confirmed_identity"], false);
    assert_eq!(body["comicvine_issue_id"], Value::Null);
    assert_eq!(body["confirmed_mappings"], json!([]));
    assert_eq!(body["has_unresolved"], false);

    // Removing before confirming: 400 with the Python message.
    let (status, body) = send(
        &state,
        call("DELETE", &format!("{base}/identity"), &token, &csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["detail"],
        format!("No confirmed ComicVine identity mapping found for issue {i}")
    );

    // Confirm.
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 1111})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["has_confirmed_identity"], true);
    assert_eq!(body["comicvine_issue_id"], "1111");
    let mapping = &body["confirmed_mappings"][0];
    assert_eq!(mapping["provider"], "comicvine");
    assert_eq!(mapping["comicvine_id"], "1111");
    assert_eq!(mapping["status"], "confirmed");
    assert_eq!(mapping["confidence"], 1.0);
    assert_eq!(mapping["evidence_source"], "user_confirmed");
    assert!(mapping["created_at"].as_str().unwrap().ends_with('Z'));
    // Re-confirming the same id is idempotent and does not queue a second job.
    let (status, _) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 1111})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // A different confirmed id on the same issue is a 400, not a silent swap.
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 2222})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["detail"],
        "issue already has a confirmed comicvine identity"
    );

    // Replace rejects the old mapping (with the reason) and confirms the new one.
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:replace"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 2222, "reason": "wrong volume"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["comicvine_issue_id"], "2222");
    assert_eq!(body["confirmed_mappings"].as_array().unwrap().len(), 1);
    let rejected: (String, Option<String>) = {
        let row = conn
            .query_one(
                "SELECT m.status, m.rejection_reason FROM issue_external_identity_mappings m \
                 JOIN external_identities e ON e.id = m.external_identity_id \
                 WHERE m.issue_id = $1 AND e.external_id = '1111'",
                &[&i],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(
        rejected,
        ("rejected".to_owned(), Some("wrong volume".to_owned()))
    );

    // Manual refresh recovers an already-confirmed identity without remapping:
    // it is one bounded awaited attempt and leaves the mapping untouched.
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/metadata:refresh"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "issue_id": i,
            "refreshed": false,
            "comicvine_issue_id": "2222",
            "outcome": "provider_not_configured",
            "retry_after_seconds": null,
        }),
        "no credential: the mapping is untouched and the outcome is truthful"
    );
    let still_confirmed: String = conn
        .query_one(
            "SELECT m.status FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE e.external_id = '2222'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(still_confirmed, "confirmed");

    // Remove: mapping becomes unresolved with evidence and confidence cleared.
    let (status, body) = send(
        &state,
        call("DELETE", &format!("{base}/identity"), &token, &csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["has_confirmed_identity"], false);
    assert_eq!(body["has_unresolved"], true);
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/metadata:refresh"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "issue_id": i,
            "refreshed": false,
            "comicvine_issue_id": null,
            "outcome": "not_confirmed",
            "retry_after_seconds": null,
        })
    );

    // Replace with the default reason when none is supplied.
    let (status, _) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 3333})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:replace"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 4444})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let reason: Option<String> = conn
        .query_one(
            "SELECT m.rejection_reason FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.issue_id = $1 AND e.external_id = '3333'",
            &[&i],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(reason.as_deref(), Some("replaced by user"));
}

/// Owner direction: map/remap must fetch creator credits synchronously. Confirm
/// and replace each invoke inline hydration after their mapping commits, so the
/// provider is called for both operations and the confirmed identity's credits
/// are visible immediately (no background worker).
#[tokio::test]
async fn confirm_and_replace_hydrate_creator_credits_inline() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-inline-credits").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Saga").await;
    let i = issue(&conn, t, "1", 1).await;
    let base = format!("/api/v2/comicvine/issues/{i}");

    let deep = |id: u32| {
        json!({
            "status_code": 1,
            "results": {
                "id": id,
                "name": "Going For It",
                "issue_number": "1",
                "cover_date": "1988-03-01",
                "store_date": "1988-03-24",
                "image": {"medium_url": "https://img.example/medium.jpg"},
                "volume": {"id": 4001, "name": "Hellblazer"},
                "person_credits": [{"id": 1, "name": "Writer", "role": "writer"}],
                "character_credits": [],
                "team_credits": [],
                "story_arc_credits": [],
                "date_last_updated": "2026-11-01 17:33:53",
            }
        })
        .to_string()
    };
    let recorder = fake(&state);
    for id in [1111, 2222] {
        recorder.push_ok(
            StatusCode::OK,
            header::HeaderMap::new(),
            Bytes::from(deep(id)),
        );
    }

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 1111})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["has_confirmed_identity"], true);

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:replace"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 2222})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let calls = fake(&state).calls();
    assert_eq!(
        calls.len(),
        2,
        "confirm and replace each fetch credits inline"
    );
    assert!(calls[0].path.starts_with("/api/issue/4000-1111/?"));
    assert!(calls[1].path.starts_with("/api/issue/4000-2222/?"));

    let metadata: Value = serde_json::from_str(
        conn.query_one(
            "SELECT metadata_json::text FROM external_identities WHERE external_id = '2222'",
            &[],
        )
        .await
        .unwrap()
        .get(0),
    )
    .unwrap();
    assert_eq!(metadata["creator_credits"][0]["name"], "Writer");
    assert_eq!(metadata["creator_credits"][0]["role"], "writer");
}

/// #5840: explicit Retry reports a truthful outcome for each class, never
/// remaps, and a failed attempt keeps the mapping and valid stored metadata.
#[tokio::test]
async fn metadata_refresh_reports_truthful_outcomes_without_remapping() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-refresh-outcomes").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Saga").await;
    let i = issue(&conn, t, "1", 1).await;
    let base = format!("/api/v2/comicvine/issues/{i}");
    let refresh = || {
        call(
            "POST",
            &format!("{base}/metadata:refresh"),
            &token,
            &csrf,
            None,
        )
    };
    let deep = |credits: Value| {
        json!({
            "results": {
                "id": 1111,
                "name": "Going For It",
                "issue_number": "1",
                "cover_date": "1988-03-01",
                "store_date": "1988-03-24",
                "image": {"medium_url": "https://img.example/medium.jpg"},
                "volume": {"id": 4001, "name": "Hellblazer"},
                "person_credits": credits,
                "character_credits": [],
                "team_credits": [],
                "story_arc_credits": [],
                "date_last_updated": "2026-11-01 17:33:53",
            }
        })
    };

    // No confirmed identity: no provider call, truthful `not_confirmed`.
    let (status, body) = send(&state, refresh()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["outcome"], "not_confirmed");
    assert_eq!(body["refreshed"], false);
    assert!(fake(&state).calls().is_empty());

    // Confirm with a provider failure: the mapping is saved, the response says
    // why hydration did not finish.
    provider_throttled(&state, "120");
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 1111})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["has_confirmed_identity"], true);
    assert_eq!(
        body["metadata_hydration"],
        json!({"outcome": "rate_limited", "retry_after_seconds": 120})
    );

    // Throttled Retry reports the provider's delay and changes nothing.
    provider_throttled(&state, "90");
    let (status, body) = send(&state, refresh()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({
            "issue_id": i,
            "refreshed": false,
            "comicvine_issue_id": "1111",
            "outcome": "rate_limited",
            "retry_after_seconds": 90,
        })
    );

    // Legitimately empty credits are a distinct, successful state.
    provider_ok(&state, deep(json!([])));
    let (status, body) = send(&state, refresh()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["outcome"], "no_credits");
    assert_eq!(body["refreshed"], true);

    // Immediate Retry succeeds and persists credits without a remap.
    provider_ok(
        &state,
        deep(json!([{"id": 1, "name": "Writer", "role": "writer"}])),
    );
    let (status, body) = send(&state, refresh()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["outcome"], "complete");
    assert_eq!(body["refreshed"], true);
    assert_eq!(body["retry_after_seconds"], Value::Null);

    // A later transient failure keeps the stored credits and the mapping.
    fake(&state).push_ok(
        StatusCode::FORBIDDEN,
        header::HeaderMap::new(),
        Bytes::new(),
    );
    let (status, body) = send(&state, refresh()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["outcome"], "provider_unavailable");
    assert_eq!(body["refreshed"], false);

    // A sparse provider answer never erases credits already stored.
    provider_ok(&state, deep(json!([])));
    let (status, body) = send(&state, refresh()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["outcome"], "complete");
    let stored: Value = serde_json::from_str(
        conn.query_one(
            "SELECT metadata_json::text FROM external_identities WHERE external_id = '1111'",
            &[],
        )
        .await
        .unwrap()
        .get(0),
    )
    .unwrap();
    assert_eq!(stored["creator_credits"][0]["name"], "Writer");

    let mappings: Vec<(String, String)> = conn
        .query(
            "SELECT e.external_id, m.status FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.issue_id = $1",
            &[&i],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        mappings,
        vec![("1111".to_owned(), "confirmed".to_owned())],
        "Retry never remaps"
    );
    assert!(
        fake(&state)
            .calls()
            .iter()
            .all(|call| call.path.starts_with("/api/issue/4000-1111/?")),
        "only the confirmed identity is ever requested"
    );
}

/// No provider credential means no hydration attempt, so the frozen identity
/// response must not gain a `metadata_hydration` key.
#[tokio::test]
async fn confirm_without_provider_key_omits_metadata_hydration() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-confirm-no-key").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Saga").await;
    let i = issue(&conn, t, "1", 1).await;
    drop(conn);

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{i}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 1111})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["has_confirmed_identity"], true);
    assert!(
        body.get("metadata_hydration").is_none(),
        "no credential means no attempt and no new response key: {body:?}"
    );
    assert!(
        fake(&state).calls().is_empty(),
        "no provider call without a credential"
    );
}

/// #5840: importing one exact issue hydrates it inside the request and reports
/// the truthful outcome; a provider failure never undoes the import.
#[tokio::test]
async fn import_issue_hydrates_the_exact_issue_inline_and_reports_the_outcome() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-import-hydrate").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();
    let import = |id: i32, title: &str| {
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": id, "title": title})),
        )
    };

    provider_ok(
        &state,
        json!({"results": {
            "id": 3001, "name": "One", "issue_number": "1", "cover_date": "1988-03-01",
            "store_date": "1988-03-24",
            "image": {"medium_url": "https://img.example/medium.jpg"},
            "volume": {"id": 4001, "name": "Hellblazer"},
            "person_credits": [{"id": 1, "name": "Writer", "role": "writer"}],
            "character_credits": [], "team_credits": [], "story_arc_credits": [],
            "date_last_updated": "2026-11-01 17:33:53",
        }}),
    );
    let (status, body) = send(&state, import(3001, "One")).await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(
        body["metadata_hydration"],
        json!({"outcome": "complete", "retry_after_seconds": null})
    );
    let stored: Value = serde_json::from_str(
        conn.query_one(
            "SELECT metadata_json::text FROM external_identities WHERE external_id = '3001'",
            &[],
        )
        .await
        .unwrap()
        .get(0),
    )
    .unwrap();
    assert_eq!(stored["creator_credits"][0]["name"], "Writer");

    // Provider failure: the import and mapping stand, the outcome says why.
    provider_throttled(&state, "60");
    let (status, body) = send(&state, import(3002, "Two")).await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(
        body["metadata_hydration"],
        json!({"outcome": "rate_limited", "retry_after_seconds": 60})
    );
    let mapped: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE e.external_id = '3002' AND m.status = 'confirmed'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapped, 1);
    assert_eq!(
        fake(&state).calls().len(),
        2,
        "one provider call per import"
    );
}

/// #5921: a missing credential and a malformed provider answer are distinct,
/// truthful failure outcomes. Neither claims a stored metadata state, and
/// neither changes the confirmed mapping.
#[tokio::test]
async fn metadata_refresh_reports_unconfigured_and_invalid_response_outcomes() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-refresh-other").await;
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Saga").await;
    let i = issue(&conn, t, "1", 1).await;
    let base = format!("/api/v2/comicvine/issues/{i}");
    let refresh = || {
        call(
            "POST",
            &format!("{base}/metadata:refresh"),
            &token,
            &csrf,
            None,
        )
    };

    // No credential: confirming still commits the identity, but no provider
    // attempt was made, so the frozen response must omit metadata_hydration.
    set_key(false);
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 1111})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["has_confirmed_identity"], true);
    assert!(body.get("metadata_hydration").is_none());

    let (status, body) = send(&state, refresh()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["outcome"], "provider_not_configured");
    assert_eq!(body["refreshed"], false);
    assert!(
        fake(&state).calls().is_empty(),
        "no credential means no provider call"
    );

    // A payload for a different identity is invalid_response, not a refresh.
    set_key(true);
    provider_ok(
        &state,
        json!({"results": {"id": 9999, "name": "Not the confirmed issue"}}),
    );
    let (status, body) = send(&state, refresh()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["outcome"], "invalid_response");
    assert_eq!(body["refreshed"], false);
    assert_eq!(fake(&state).calls().len(), 1);

    let metadata: Value = serde_json::from_str(
        conn.query_one(
            "SELECT metadata_json::text FROM external_identities WHERE external_id = '1111'",
            &[],
        )
        .await
        .unwrap()
        .get(0),
    )
    .unwrap();
    assert_eq!(metadata, json!({}), "a bad answer changes no metadata");
    let mappings: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings \
             WHERE issue_id = $1 AND status = 'confirmed'",
            &[&i],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mappings, 1, "a failure never changes the confirmed mapping");
}

/// Seed a confirmed ComicVine identity with valid stored metadata for an
/// existing issue. HTTP regressions use it to prove that a failed hydration
/// leaves both the mapping and the stored metadata exactly as they were.
async fn seed_confirmed_issue_identity(
    conn: &deadpool_postgres::Object,
    issue_id: i32,
    external_id: &str,
    metadata: &Value,
) -> i32 {
    let identity_id: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', $1, $2::jsonb, now(), now()) RETURNING id",
            &[&external_id, metadata],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
            (issue_id, external_identity_id, status, evidence_source, evidence_json, \
             confidence, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'user_confirmed', '{}'::json, 1.0, now(), now())",
        &[&issue_id, &identity_id],
    )
    .await
    .unwrap();
    identity_id
}

/// The provider request never resolves, so the request-relative hydration
/// budget is the only clock: no socket, no sleep, no timeout manipulation in
/// the handler. The call is still recorded, so the test proves a real attempt
/// was made before the deadline expired.
struct PendingHydrationOutbound {
    calls: AtomicUsize,
}

impl OutboundHttp for PendingHydrationOutbound {
    fn send(&self, _host: &str, _request: OutboundRequest) -> OutboundFuture {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::pending())
    }

    fn is_fake(&self) -> bool {
        true
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// #5921: an exhausted hydration budget is `timeout` (no retry delay), never a
/// claimed refresh. The confirmed mapping and valid stored metadata survive.
#[tokio::test]
async fn metadata_refresh_reports_timeout_and_preserves_state() {
    let outbound = Arc::new(PendingHydrationOutbound {
        calls: AtomicUsize::new(0),
    });
    let (state, token, csrf, user_id, _guard) = setup_user_with(
        "cvv2-refresh-timeout",
        2,
        Some(outbound.clone() as Arc<dyn OutboundHttp>),
    )
    .await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Saga").await;
    let i = issue(&conn, t, "1", 1).await;
    let stored = json!({
        "marker": "kept",
        "creator_credits": [{"id": 9, "name": "Kept", "role": "writer"}],
    });
    seed_confirmed_issue_identity(&conn, i, "3333", &stored).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{i}/metadata:refresh"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["outcome"], "timeout");
    assert_eq!(body["refreshed"], false);
    assert_eq!(body["comicvine_issue_id"], "3333");
    assert_eq!(body["retry_after_seconds"], Value::Null);
    assert_eq!(
        outbound.calls.load(Ordering::SeqCst),
        1,
        "a provider attempt was made"
    );

    let metadata: Value = serde_json::from_str(
        conn.query_one(
            "SELECT metadata_json::text FROM external_identities WHERE external_id = '3333'",
            &[],
        )
        .await
        .unwrap()
        .get(0),
    )
    .unwrap();
    assert_eq!(metadata, stored, "timeout never overwrites valid metadata");
    let confirmed: Vec<String> = conn
        .query(
            "SELECT e.external_id FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.issue_id = $1 AND m.status = 'confirmed'",
            &[&i],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(confirmed, vec!["3333".to_owned()], "timeout never remaps");
}

/// Closes the request's own pool while the provider answer is in flight. The
/// hydration lookup has already checked out its connection and drops it before
/// the provider call, so the *fresh* checkout at persist time fails locally.
/// This is the HTTP-level twin of the provider unit test for checkout and
/// persist errors: no socket, no DDL, and no other test's pool is affected.
struct PersistFailureOutbound {
    pool: std::sync::Mutex<Option<deadpool_postgres::Pool>>,
    body: Bytes,
    calls: AtomicUsize,
}

impl OutboundHttp for PersistFailureOutbound {
    fn send(&self, _host: &str, _request: OutboundRequest) -> OutboundFuture {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let pool = self.pool.lock().unwrap().clone().expect("pool configured");
        let body = self.body.clone();
        Box::pin(async move {
            pool.close();
            Ok::<_, OutboundError>(OutboundResponse {
                status: StatusCode::OK,
                headers: header::HeaderMap::new(),
                body: Body::from(body),
            })
        })
    }

    fn is_fake(&self) -> bool {
        true
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// #5921: a local persistence failure is distinct from a provider failure.
/// `metadata:refresh` must say `persist_failed`, leave the confirmed mapping
/// alone and keep the valid stored metadata that was there before the retry.
#[tokio::test]
async fn metadata_refresh_reports_persist_failed_and_preserves_state() {
    let external_id = "4444";
    let body = json!({
        "status_code": 1,
        "error": "OK",
        "results": {
            "id": 4444,
            "name": "Going For It",
            "issue_number": "1",
            "cover_date": "1988-03-01",
            "store_date": "1988-03-24",
            "image": {"medium_url": "https://img.example/medium.jpg"},
            "volume": {"id": 4001, "name": "Hellblazer"},
            "person_credits": [{"id": 1, "name": "Writer", "role": "writer"}],
            "character_credits": [],
            "team_credits": [],
            "story_arc_credits": [],
            "date_last_updated": "2026-11-01 17:33:53",
        }
    })
    .to_string();
    let outbound = Arc::new(PersistFailureOutbound {
        pool: std::sync::Mutex::new(None),
        body: Bytes::from(body),
        calls: AtomicUsize::new(0),
    });
    let (state, token, csrf, user_id, _guard) = setup_user_with(
        "cvv2-refresh-persist",
        2,
        Some(outbound.clone() as Arc<dyn OutboundHttp>),
    )
    .await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Saga").await;
    let i = issue(&conn, t, "1", 1).await;
    *outbound.pool.lock().unwrap() = Some(state.pool.clone());
    let stored = json!({
        "marker": "kept",
        "creator_credits": [{"id": 9, "name": "Kept", "role": "writer"}],
    });
    seed_confirmed_issue_identity(&conn, i, external_id, &stored).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{i}/metadata:refresh"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["outcome"], "persist_failed");
    assert_eq!(body["refreshed"], false);
    assert_eq!(body["comicvine_issue_id"], external_id);
    assert_eq!(body["retry_after_seconds"], Value::Null);
    assert_eq!(outbound.calls.load(Ordering::SeqCst), 1);

    let metadata: Value = serde_json::from_str(
        conn.query_one(
            "SELECT metadata_json::text FROM external_identities WHERE external_id = $1",
            &[&external_id],
        )
        .await
        .unwrap()
        .get(0),
    )
    .unwrap();
    assert_eq!(
        metadata, stored,
        "a failed persist never overwrites valid metadata"
    );
    let confirmed: Vec<String> = conn
        .query(
            "SELECT e.external_id FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.issue_id = $1 AND m.status = 'confirmed'",
            &[&i],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        confirmed,
        vec![external_id.to_owned()],
        "a failed persist never remaps"
    );
}

/// Remaps A to B while A's provider answer is in flight, then returns A's
/// deep metadata. This is the HTTP-level twin of the provider unit regression:
/// the late answer must be discarded after the issue is confirmed to B.
struct RemapDuringHttpHydration {
    // Filled from the test state after setup, because the state owns the pool
    // and seeds the issue id that the fake must remap mid-flight.
    pool: std::sync::Mutex<Option<deadpool_postgres::Pool>>,
    issue_id: std::sync::Mutex<Option<i32>>,
    body: Bytes,
    calls: AtomicUsize,
}

impl OutboundHttp for RemapDuringHttpHydration {
    fn send(&self, _host: &str, _request: OutboundRequest) -> OutboundFuture {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let pool = self.pool.lock().unwrap().clone().expect("pool configured");
        let issue_id = self.issue_id.lock().unwrap().expect("issue id configured");
        let body = self.body.clone();
        Box::pin(async move {
            let connection = pool.get().await.expect("remap connection");
            connection
                .execute(
                    "UPDATE issue_external_identity_mappings \
                     SET status = 'rejected' WHERE issue_id = $1 AND status = 'confirmed'",
                    &[&issue_id],
                )
                .await
                .expect("reject identity A");
            let b_id: i32 = connection
                .query_one(
                    "INSERT INTO external_identities \
                        (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
                     VALUES ('comicvine', 'issue', '7777', '{\"marker\": \"B\"}'::json, now(), now()) \
                     RETURNING id",
                    &[],
                )
                .await
                .expect("identity B")
                .get(0);
            connection
                .execute(
                    "INSERT INTO issue_external_identity_mappings \
                        (issue_id, external_identity_id, status, evidence_source, \
                         evidence_json, confidence, created_at, updated_at) \
                     VALUES ($1, $2, 'confirmed', 'user_confirmed', '{}'::json, 1.0, now(), now())",
                    &[&issue_id, &b_id],
                )
                .await
                .expect("confirm identity B");
            Ok::<_, OutboundError>(OutboundResponse {
                status: StatusCode::OK,
                headers: header::HeaderMap::new(),
                body: Body::from(body),
            })
        })
    }

    fn is_fake(&self) -> bool {
        true
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// #5921 HTTP regression for a concurrent A -> B remap: `metadata:refresh`
/// binds to identity A, but a late answer for A must not be stored after the
/// issue was remapped to B while the provider request was in flight.
#[tokio::test]
async fn metadata_refresh_discards_late_result_after_remap_to_b() {
    let body = json!({
        "status_code": 1,
        "error": "OK",
        "results": {
            "id": 1111,
            "name": "Going For It",
            "issue_number": "1",
            "cover_date": "1988-03-01",
            "store_date": "1988-03-24",
            "image": {"medium_url": "https://img.example/medium.jpg"},
            "volume": {"id": 4001, "name": "Hellblazer"},
            "person_credits": [{"id": 1, "name": "Writer", "role": "writer"}],
            "character_credits": [],
            "team_credits": [],
            "story_arc_credits": [],
            "date_last_updated": "2026-11-01 17:33:53",
        }
    })
    .to_string();
    let outbound = Arc::new(RemapDuringHttpHydration {
        pool: std::sync::Mutex::new(None),
        issue_id: std::sync::Mutex::new(None),
        body: Bytes::from(body),
        calls: AtomicUsize::new(0),
    });
    let (state, token, csrf, user_id, _guard) = setup_user_with(
        "cvv2-refresh-remap",
        2,
        Some(outbound.clone() as Arc<dyn OutboundHttp>),
    )
    .await;
    set_key(true);

    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Saga").await;
    let i = issue(&conn, t, "1", 1).await;
    *outbound.pool.lock().unwrap() = Some(state.pool.clone());
    *outbound.issue_id.lock().unwrap() = Some(i);
    let a_id: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', '1111', '{}'::json, now(), now()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
            (issue_id, external_identity_id, status, evidence_source, evidence_json, \
             confidence, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'user_confirmed', '{}'::json, 1.0, now(), now())",
        &[&i, &a_id],
    )
    .await
    .unwrap();

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{i}/metadata:refresh"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["comicvine_issue_id"], "1111");
    assert_eq!(body["outcome"], "not_confirmed");
    assert_eq!(body["refreshed"], false);
    assert_eq!(outbound.calls.load(Ordering::SeqCst), 1);

    let a_metadata: String = conn
        .query_one(
            "SELECT metadata_json::text FROM external_identities WHERE id = $1",
            &[&a_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        serde_json::from_str::<Value>(&a_metadata).unwrap(),
        json!({}),
        "late A result must not be persisted"
    );
    let b_metadata: String = conn
        .query_one(
            "SELECT metadata_json::text FROM external_identities WHERE external_id = '7777'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        serde_json::from_str::<Value>(&b_metadata).unwrap(),
        json!({"marker": "B"}),
        "identity B metadata must be untouched"
    );
    let confirmed: String = conn
        .query_one(
            "SELECT e.external_id FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.issue_id = $1 AND m.status = 'confirmed'",
            &[&i],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(confirmed, "7777", "the remap stands");
}

#[tokio::test]
async fn identity_mutations_are_owner_scoped() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-owner").await;
    set_key(false);
    let (other_token, other_csrf, other_id) = register_extra_user(&state, "cvv2-other").await;
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Mine").await;
    let i = issue(&conn, t, "1", 1).await;
    let base = format!("/api/v2/comicvine/issues/{i}");
    let _ = other_id;
    let missing = format!("Issue {i} not found");
    for (method, path, body) in [
        ("GET", format!("{base}/identity"), None),
        ("DELETE", format!("{base}/identity"), None),
        (
            "POST",
            format!("{base}/identity:confirm"),
            Some(json!({"comicvine_issue_id": 5})),
        ),
        (
            "POST",
            format!("{base}/identity:replace"),
            Some(json!({"comicvine_issue_id": 5})),
        ),
        ("POST", format!("{base}/metadata:refresh"), None),
        (
            "POST",
            format!("{base}/metadata:correct"),
            Some(json!({"field_name": "name", "canonical_value": "x"})),
        ),
        ("GET", format!("{base}/metadata:corrections"), None),
        (
            "POST",
            format!("{base}/metadata:revert"),
            Some(json!({"correction_id": 1})),
        ),
    ] {
        let (status, resp) =
            send(&state, call(method, &path, &other_token, &other_csrf, body)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}: {resp:?}");
        assert_eq!(resp["detail"], missing, "{method} {path}");
    }
    // Nothing was written for the non-owner.
    let count: i64 = conn
        .query_one("SELECT count(*) FROM issue_external_identity_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 0);
    let _ = (token, csrf);
}

#[tokio::test]
async fn concurrent_confirms_leave_exactly_one_confirmed_identity() {
    let (state, token, csrf, user_id, _guard) = setup_user_with("cvv2-race", 8, None).await;
    set_key(false);
    // An 8-connection pool lets the four transactions really overlap; the
    // reader's queue lock is what serializes them (#4631578582).
    let (t, i) = {
        let conn = state.pool.get().await.unwrap();
        let t = thread(&conn, user_id, "Race").await;
        let i = issue(&conn, t, "1", 1).await;
        (t, i)
    };
    let _ = t;
    let path = format!("/api/v2/comicvine/issues/{i}/identity:confirm");
    let mut handles = Vec::new();
    for cv in [7001, 7002, 7003, 7004] {
        let state = state.clone();
        let (token, csrf, path) = (token.clone(), csrf.clone(), path.clone());
        handles.push(tokio::spawn(async move {
            send(
                &state,
                call(
                    "POST",
                    &path,
                    &token,
                    &csrf,
                    Some(json!({"comicvine_issue_id": cv})),
                ),
            )
            .await
        }));
    }
    let mut ok = 0;
    for handle in handles {
        let (status, body) = handle.await.unwrap();
        match status {
            StatusCode::OK => ok += 1,
            StatusCode::BAD_REQUEST => {
                assert_eq!(
                    body["detail"],
                    "issue already has a confirmed comicvine identity"
                )
            }
            other => panic!("unexpected {other}: {body:?}"),
        }
    }
    assert_eq!(ok, 1, "exactly one concurrent confirm may win");
    let conn = state.pool.get().await.unwrap();
    let confirmed: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings WHERE issue_id = $1 AND status = 'confirmed'",
            &[&i],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(confirmed, 1);
}

#[tokio::test]
async fn metadata_corrections_apply_list_revert() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-corr").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Corr").await;
    let i = issue(&conn, t, "1", 1).await;
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', '9001', $1, NOW(), NOW()) RETURNING id",
            &[&json!({"name": "Provider Name"})],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at, evidence_json) VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&i, &identity],
    )
    .await
    .unwrap();
    let base = format!("/api/v2/comicvine/issues/{i}");

    let (status, body) = send(
        &state,
        call(
            "GET",
            &format!("{base}/metadata:corrections"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"issue_id": i, "corrections": []}));

    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/metadata:correct"),
            &token,
            &csrf,
            Some(json!({"field_name": "name", "canonical_value": "My Name", "reason": "typo"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let correction = &body["corrections"][0];
    assert_eq!(correction["field_name"], "name");
    assert_eq!(correction["provider_value"], "Provider Name");
    assert_eq!(correction["canonical_value"], "My Name");
    assert_eq!(correction["provenance"], "user_correction");
    assert_eq!(correction["created_by"], user_id);
    assert!(correction["created_at"].as_str().unwrap().ends_with('Z'));
    let cid = correction["id"].as_i64().unwrap();

    // A field the provider never supplied stores no provider value.
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/metadata:correct"),
            &token,
            &csrf,
            Some(json!({"field_name": "cover_date", "canonical_value": "2020-01-01"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["corrections"][1]["provider_value"], Value::Null);

    // Revert is soft; a second revert of the same id is a 400.
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/metadata:revert"),
            &token,
            &csrf,
            Some(json!({"correction_id": cid})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["corrections"].as_array().unwrap().len(), 1);
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("{base}/metadata:revert"),
            &token,
            &csrf,
            Some(json!({"correction_id": cid})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["detail"], format!("Correction {cid} not found"));
}

#[tokio::test]
async fn identity_removal_and_readd_leave_thread_series_metadata_untouched() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-5487").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Superman").await;
    let i = issue(&conn, t, "4", 1).await;
    let metadata = json!({"volume": {"id": 4050, "name": "Superman (2018)"}, "publisher": {"name": "DC Comics"}, "start_year": 2023});
    let series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'series', '4050', $1, NOW(), NOW()) RETURNING id",
            &[&metadata],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, \
         confidence, created_at, updated_at) VALUES ($1, $2, 'confirmed', 1.0, NOW(), NOW())",
        &[&t, &series_identity],
    )
    .await
    .unwrap();
    let snapshot = |conn: Conn| async move {
        let row = conn
            .query_one(
                "SELECT m.status, m.confidence, e.metadata_json FROM thread_external_series_mappings m \
                 JOIN external_identities e ON e.id = m.external_identity_id WHERE m.thread_id = $1",
                &[&t],
            )
            .await
            .unwrap();
        (
            row.get::<_, String>(0),
            row.get::<_, Option<f64>>(1),
            row.get::<_, Value>(2),
        )
    };
    let before = snapshot(state.pool.get().await.unwrap()).await;
    let base = format!("/api/v2/comicvine/issues/{i}/identity");
    for step in 0..2 {
        let (status, _) = send(
            &state,
            call(
                "POST",
                &format!("{base}:confirm"),
                &token,
                &csrf,
                Some(json!({"comicvine_issue_id": 8800 + step})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send(&state, call("DELETE", &base, &token, &csrf, None)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(snapshot(state.pool.get().await.unwrap()).await, before);
    }
}

type Pending = tokio::task::JoinHandle<(StatusCode, Value)>;

/// Deterministic signal that `expected` requests are blocked on the reader's
/// queue advisory lock: poll `pg_locks` for ungranted waiters on that exact
/// key. No sleeps or deadlines. A writer that skips the queue lock never
/// becomes a waiter and instead runs to completion, which fails the test
/// immediately instead of hanging it.
async fn wait_for_queue_lock_waiters(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    expected: i64,
    pending: &[&Pending],
) {
    loop {
        let waiting: i64 = tx
            .query_one(
                "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND NOT granted \
                 AND classid = 699001 AND objid = $1::int4::oid \
                 AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        if waiting >= expected {
            return;
        }
        assert!(
            pending.iter().all(|handle| !handle.is_finished()),
            "a writer finished while the reader's queue lock was held: it never took the queue lock"
        );
        tokio::task::yield_now().await;
    }
}

async fn hold_queue_lock(
    conn: &mut deadpool_postgres::Object,
    user_id: i32,
) -> deadpool_postgres::Transaction<'_> {
    let tx = conn.transaction().await.unwrap();
    tx.execute(
        "SELECT pg_advisory_xact_lock($1, $2)",
        &[&699001_i32, &user_id],
    )
    .await
    .unwrap();
    tx
}

fn spawn_send(state: &Arc<AppState>, request: Request<Body>) -> Pending {
    let state = state.clone();
    tokio::spawn(async move { send(&state, request).await })
}

/// Holds the reader's queue advisory lock in one session and proves a request
/// is blocked on it BEFORE it takes any thread/issue row lock (lock order:
/// queue lock first, then row locks; #5398/#5419). While the request waits, a
/// second session must still be able to `FOR UPDATE NOWAIT` the issue row.
async fn assert_queue_lock_precedes_row_locks(
    state: &Arc<AppState>,
    user_id: i32,
    issue_id: i32,
    request: Request<Body>,
) -> (StatusCode, Value) {
    let mut holder = state.pool.get().await.unwrap();
    let tx = hold_queue_lock(&mut holder, user_id).await;
    let pending = spawn_send(state, request);
    wait_for_queue_lock_waiters(&tx, user_id, 1, &[&pending]).await;
    tx.query_one(
        "SELECT id FROM issues WHERE id = $1 FOR UPDATE NOWAIT",
        &[&issue_id],
    )
    .await
    .expect("writer took an issue row lock before the queue lock");
    tx.commit().await.unwrap();
    drop(holder);
    pending.await.unwrap()
}

#[tokio::test]
async fn identity_writers_take_the_queue_lock_before_row_locks() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-lockorder").await;
    set_key(false);
    let (t, i) = {
        let conn = state.pool.get().await.unwrap();
        let t = thread(&conn, user_id, "Locks").await;
        (t, issue(&conn, t, "1", 1).await)
    };
    let _ = t;
    let (status, body) = assert_queue_lock_precedes_row_locks(
        &state,
        user_id,
        i,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{i}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 9101})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, body) = assert_queue_lock_precedes_row_locks(
        &state,
        user_id,
        i,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{i}/identity:replace"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 9102, "reason": "wrong"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, body) = assert_queue_lock_precedes_row_locks(
        &state,
        user_id,
        i,
        call(
            "DELETE",
            &format!("/api/v2/comicvine/issues/{i}/identity"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["has_confirmed_identity"], false);
}

#[tokio::test]
async fn identity_writers_serialize_with_sibling_queue_writers() {
    let (state, token, csrf, user_id, _guard) = setup_user_with("cvv2-siblings", 8, None).await;
    set_key(false);
    let (confirm_issue, deleted_issue) = {
        let conn = state.pool.get().await.unwrap();
        let t = thread(&conn, user_id, "Siblings").await;
        (issue(&conn, t, "1", 1).await, issue(&conn, t, "2", 2).await)
    };
    let mut holder = state.pool.get().await.unwrap();
    let tx = hold_queue_lock(&mut holder, user_id).await;
    let confirm = spawn_send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{confirm_issue}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 9301})),
        ),
    );
    let delete = spawn_send(
        &state,
        call(
            "DELETE",
            &format!("/api/v2/issues/{deleted_issue}"),
            &token,
            &csrf,
            None,
        ),
    );
    wait_for_queue_lock_waiters(&tx, user_id, 2, &[&confirm, &delete]).await;
    tx.commit().await.unwrap();
    drop(holder);
    let (status, body) = confirm.await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["comicvine_issue_id"], "9301");
    let (status, body) = delete.await.unwrap();
    assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");
    let conn = state.pool.get().await.unwrap();
    let remaining: i64 = conn
        .query_one(
            "SELECT count(*) FROM issues WHERE id = $1",
            &[&deleted_issue],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(remaining, 0, "the sibling issue delete committed");
}
#[tokio::test]
async fn request_coercion_matches_the_python_models() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-lax").await;
    set_key(false);
    let issues: Vec<i32> = {
        let conn = state.pool.get().await.unwrap();
        let t = thread(&conn, user_id, "Lax").await;
        let mut ids = Vec::new();
        for n in 1..=5 {
            ids.push(issue(&conn, t, &n.to_string(), n).await);
        }
        ids
    };
    let confirm = |issue: i32, body: Value| {
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{issue}/identity:confirm"),
            &token,
            &csrf,
            Some(body),
        )
    };
    for (issue, body, expected_id) in [
        (issues[0], json!({"comicvine_issue_id": "9401"}), "9401"),
        (issues[1], json!({"comicvine_issue_id": 9402.0}), "9402"),
        (issues[2], json!({"comicvine_issue_id": true}), "1"),
        (issues[3], json!({"comicvine_issue_id": 0}), "0"),
    ] {
        let (status, got) = send(&state, confirm(issue, body.clone())).await;
        assert_eq!(status, StatusCode::OK, "{body}: {got:?}");
        assert_eq!(got["comicvine_issue_id"], expected_id, "{body}");
    }
    let (status, got) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{}.0/identity:replace", issues[3]),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": -7})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{got:?}");
    assert_eq!(got["comicvine_issue_id"], "-7");

    let (status, got) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{}/metadata:correct", issues[4]),
            &token,
            &csrf,
            Some(json!({"field_name": "", "canonical_value": ""})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{got:?}");
    assert_eq!(got["corrections"][0]["field_name"], "");

    let expected = json!({"detail": "Validation failed"});
    for (path, body) in [
        (
            format!("/api/v2/comicvine/issues/{}/identity:confirm", issues[4]),
            json!({"comicvine_issue_id": 5.5}),
        ),
        (
            format!("/api/v2/comicvine/issues/{}/identity:confirm", issues[4]),
            json!({"comicvine_issue_id": null}),
        ),
        (
            format!("/api/v2/comicvine/issues/{}/metadata:correct", issues[4]),
            json!({"field_name": "a", "canonical_value": "b", "reason": "x".repeat(501)}),
        ),
        (
            format!("/api/v2/comicvine/issues/{}/identity:replace", issues[4]),
            json!({"comicvine_issue_id": 1, "reason": "x".repeat(501)}),
        ),
        (
            format!("/api/v2/comicvine/issues/{}/identity:confirm", issues[4]),
            json!({}),
        ),
        (
            format!("/api/v2/comicvine/issues/{}/metadata:correct", issues[4]),
            json!({"field_name": "a", "canonical_value": 5}),
        ),
        (
            format!("/api/v2/comicvine/issues/{}/metadata:revert", issues[4]),
            json!({"correction_id": "x"}),
        ),
        (
            format!("/api/v2/comicvine/issues/{}/metadata:correct", issues[4]),
            json!({"field_name": "f".repeat(101), "canonical_value": "b"}),
        ),
    ] {
        let (status, got) = send(
            &state,
            call("POST", &path, &token, &csrf, Some(body.clone())),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{path} {body}: {got:?}"
        );
        assert_eq!(got, expected, "{path} {body}");
    }
}

/// Python `str(metadata_json.get(field, "")) or None` (#4636390879), with
/// the identity metadata stored as raw JSON text so object key order is the
/// document's, as Python's `json.loads` keeps it.
#[tokio::test]
async fn correction_provider_values_use_python_str() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-provider-str").await;
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Str").await;
    let i = issue(&conn, t, "1", 1).await;
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', '9601', \
             '{\"cover_date\": null, \"flag\": true, \"count\": 3, \"ratio\": 1.0, \
               \"volume\": {\"name\": \"Saga\", \"id\": 9}, \"tags\": [1, \"it''s\", null], \
               \"empty\": \"\", \"name\": \"Pilot\"}'::json, NOW(), NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at, evidence_json) VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&i, &identity],
    )
    .await
    .unwrap();
    drop(conn);
    let path = format!("/api/v2/comicvine/issues/{i}/metadata:correct");
    for (field, expected) in [
        ("cover_date", json!("None")),
        ("flag", json!("True")),
        ("count", json!("3")),
        ("ratio", json!("1.0")),
        ("volume", json!("{'name': 'Saga', 'id': 9}")),
        ("tags", json!("[1, \"it's\", None]")),
        ("empty", Value::Null),
        ("missing", Value::Null),
        ("name", json!("Pilot")),
    ] {
        let (status, body) = send(
            &state,
            call(
                "POST",
                &path,
                &token,
                &csrf,
                Some(json!({"field_name": field, "canonical_value": "x"})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{field}: {body:?}");
        let last = body["corrections"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(last["field_name"], field);
        assert_eq!(last["provider_value"], expected, "{field}");
    }
}

// ---------------------------------------------------------------------------
// Chunk D: single-issue import.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn import_issue_creates_thread_identity_and_reading_order_slot() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impissue").await;
    set_key(false);
    let (other_token, other_csrf, _) = register_extra_user(&state, "cvv2-impother").await;
    let conn = state.pool.get().await.unwrap();
    let order: i32 = conn
        .query_one(
            "INSERT INTO reading_orders (user_id, name) VALUES ($1, 'Arc') RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let a = thread(&conn, user_id, "A").await;
    let b = thread(&conn, user_id, "B").await;
    for (thread_id, pos) in [(a, 1), (b, 2)] {
        conn.execute(
            "INSERT INTO reading_order_items (reading_order_id, thread_id, position) VALUES ($1, $2, $3)",
            &[&order, &thread_id, &pos],
        )
        .await
        .unwrap();
    }

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "  Annual Special ", "comicvine_issue_id": 555, "issue_number": "7",
                "reading_order_id": order, "anchor_before_thread_id": a, "anchor_after_thread_id": b
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let new_thread = body["thread_id"].as_i64().unwrap() as i32;
    assert_eq!(body["reading_order_id"], order);
    assert_eq!(body["position"], 2);
    assert_eq!(body["total_items"], 3);
    let row = conn
        .query_one(
            "SELECT title, total_issues, issues_remaining, status FROM threads WHERE id = $1",
            &[&new_thread],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "Annual Special");
    assert_eq!(
        (row.get::<_, Option<i32>>(1), row.get::<_, Option<i32>>(2)),
        (Some(1), Some(1))
    );
    let positions: Vec<(i32, i32)> = conn
        .query("SELECT thread_id, position FROM reading_order_items WHERE reading_order_id = $1 ORDER BY position", &[&order])
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(positions, vec![(a, 1), (new_thread, 2), (b, 3)]);
    let mapped: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m JOIN issues i ON i.id = m.issue_id \
             WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&new_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapped, 1);

    // Duplicate physical issue: 409 with the structured Python body.
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({"title": "Again", "comicvine_issue_id": 555})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let existing = body["detail"]["existing_issue_id"].as_i64().unwrap();
    assert_eq!(body["detail"]["code"], "duplicate_physical_issue");
    assert_eq!(body["detail"]["comicvine_issue_id"], 555);
    assert_eq!(
        body["detail"]["message"],
        format!("ComicVine issue 555 already exists as issue {existing}")
    );

    // Another reader's copy never blocks, and a foreign reading order is a 404.
    let (status, _) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &other_token,
            &other_csrf,
            Some(json!({"title": "Theirs", "comicvine_issue_id": 555})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &other_token,
            &other_csrf,
            Some(json!({"title": "X", "comicvine_issue_id": 556, "reading_order_id": order})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["detail"], format!("Reading order {order} not found"));
}

/// Python `request.issue_number or "1"` (#4636390879): a missing, null or
/// empty issue number is stored as `"1"`; Python stores `title.strip()`.
#[tokio::test]
async fn import_issue_defaults_the_issue_number_and_strips_the_title() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-impnumber").await;
    for (n, number, stored) in [
        (0, Value::Null, "1"),
        (1, json!(""), "1"),
        (2, json!("Annual 1"), "Annual 1"),
    ] {
        let mut body = json!({"title": "   ", "comicvine_issue_id": 9500 + n});
        if n != 0 {
            body["issue_number"] = number.clone();
        }
        let (status, got) = send(
            &state,
            call(
                "POST",
                "/api/v2/comicvine/issues:import",
                &token,
                &csrf,
                Some(body),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{number}: {got:?}");
        let conn = state.pool.get().await.unwrap();
        let row = conn
            .query_one(
                "SELECT t.title, i.issue_number FROM issues i JOIN threads t ON t.id = i.thread_id \
                 WHERE i.id = $1",
                &[&(got["issue_id"].as_i64().unwrap() as i32)],
            )
            .await
            .unwrap();
        assert_eq!(
            row.get::<_, String>(0),
            "",
            "Python stores the stripped title"
        );
        assert_eq!(row.get::<_, String>(1), stored, "{number}");
    }
}

#[tokio::test]
async fn import_issue_requires_auth_csrf_and_uses_the_validation_contract() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-impcontract").await;
    let path = "/api/v2/comicvine/issues:import";
    let body = json!({"title": "X", "comicvine_issue_id": 1}).to_string();
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header("x-csrf-token", "pair")
        .header(header::COOKIE, "csrf_token=pair")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.clone()))
        .unwrap();
    assert_eq!(send(&state, request).await.0, StatusCode::UNAUTHORIZED);
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap();
    assert_eq!(send(&state, request).await.0, StatusCode::FORBIDDEN);
    let expected = json!({"detail": "Validation failed"});
    for body in [
        json!({}),
        json!({"title": "", "comicvine_issue_id": 1}),
        json!({"title": "t".repeat(201), "comicvine_issue_id": 1}),
        json!({"title": "x", "comicvine_issue_id": 0}),
        json!({"title": "x", "comicvine_issue_id": "abc"}),
        json!({"title": "x", "comicvine_issue_id": 1, "issue_number": "9".repeat(51)}),
        json!({"title": "x", "comicvine_issue_id": 1, "reading_order_id": 0}),
        json!({"title": "x", "comicvine_issue_id": 1, "anchor_before_thread_id": -1}),
        json!({"title": "x", "comicvine_issue_id": 1, "anchor_after_thread_id": 1.5}),
        json!({"title": 5, "comicvine_issue_id": 1}),
    ] {
        let (status, got) = send(
            &state,
            call("POST", path, &token, &csrf, Some(body.clone())),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {got:?}");
        assert_eq!(got, expected, "{body}");
    }
    // Lax ints like Pydantic: "9405" and 9406.0 are accepted.
    for (n, id) in [json!("9405"), json!(9406.0)].into_iter().enumerate() {
        let (status, got) = send(
            &state,
            call(
                "POST",
                path,
                &token,
                &csrf,
                Some(json!({"title": format!("Lax {n}"), "comicvine_issue_id": id})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{got:?}");
    }
    let conn = state.pool.get().await.unwrap();
    let threads: i64 = conn
        .query_one("SELECT count(*) FROM threads", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 2, "only the two valid imports wrote");
}

/// Holding the reader's queue lock blocks the import before its duplicate
/// check and queue-position read (pg_locks waiter polling, no sleeps).
#[tokio::test]
async fn import_issue_takes_the_queue_lock_first() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-implock").await;
    let mut holder = state.pool.get().await.unwrap();
    let tx = hold_queue_lock(&mut holder, user_id).await;
    let pending = spawn_send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({"title": "Imported", "comicvine_issue_id": 9103})),
        ),
    );
    wait_for_queue_lock_waiters(&tx, user_id, 1, &[&pending]).await;
    let threads: i64 = tx
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 0, "nothing is written before the queue lock");
    tx.commit().await.unwrap();
    drop(holder);
    let (status, body) = pending.await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
}

/// Two imports and a sibling queue writer (issue delete) all wait on the
/// reader's queue lock; once released, the imports get distinct queue slots.
#[tokio::test]
async fn imports_serialize_with_sibling_queue_writers() {
    let (state, token, csrf, user_id, _guard) = setup_user_with("cvv2-impsiblings", 8, None).await;
    let deleted_issue = {
        let conn = state.pool.get().await.unwrap();
        let t = thread(&conn, user_id, "Siblings").await;
        issue(&conn, t, "1", 1).await
    };
    let mut holder = state.pool.get().await.unwrap();
    let tx = hold_queue_lock(&mut holder, user_id).await;
    let delete = spawn_send(
        &state,
        call(
            "DELETE",
            &format!("/api/v2/issues/{deleted_issue}"),
            &token,
            &csrf,
            None,
        ),
    );
    let imports: Vec<Pending> = [9302, 9303]
        .into_iter()
        .map(|cv| {
            spawn_send(
                &state,
                call(
                    "POST",
                    "/api/v2/comicvine/issues:import",
                    &token,
                    &csrf,
                    Some(json!({"title": format!("Sibling {cv}"), "comicvine_issue_id": cv})),
                ),
            )
        })
        .collect();
    wait_for_queue_lock_waiters(&tx, user_id, 3, &[&delete, &imports[0], &imports[1]]).await;
    tx.commit().await.unwrap();
    drop(holder);
    let (status, body) = delete.await.unwrap();
    assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");
    let mut threads = Vec::new();
    for import in imports {
        let (status, body) = import.await.unwrap();
        assert_eq!(status, StatusCode::CREATED, "{body:?}");
        threads.push(body["thread_id"].as_i64().unwrap() as i32);
    }
    let conn = state.pool.get().await.unwrap();
    let positions: Vec<i32> = conn
        .query(
            "SELECT queue_position FROM threads WHERE id = ANY($1) ORDER BY id",
            &[&threads],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(positions.len(), 2);
    assert_ne!(
        positions[0], positions[1],
        "imports must not share a queue slot"
    );
}

// Chunk D extension (#6417): issue import joins the thread confirmed to the
// ComicVine volume instead of creating a near-duplicate second series.
// ---------------------------------------------------------------------------

/// Seed one confirmed ComicVine series mapping for `thread_id` (#6417).
async fn confirm_series(conn: &Conn, thread_id: i32, volume: i32) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', $1, $2, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET external_url = EXCLUDED.external_url RETURNING id",
            &[
                &volume.to_string(),
                &format!("https://comicvine.gamespot.com/volume/4050-{volume}/"),
            ],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'comicvine_series_import', 1.0, now(), now()) \
         ON CONFLICT ON CONSTRAINT uq_thread_external_series_mapping \
         DO UPDATE SET status = 'confirmed'",
        &[&thread_id, &identity],
    )
    .await
    .unwrap();
}

/// The import joins the single thread confirmed to the volume: natural order
/// placement shifts later issues, counters and next-unread re-derive, and a
/// thread already in the selected reading order keeps one membership.
#[tokio::test]
async fn import_issue_joins_the_thread_confirmed_to_the_volume() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impjoin").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let joined = thread(&conn, user_id, "The Series").await;
    // Existing issues 1 and 3; importing 2 must slot between them and shift 3.
    let issue_one = issue(&conn, joined, "1", 1).await;
    let issue_three = issue(&conn, joined, "3", 2).await;
    confirm_series(&conn, joined, 4242).await;
    let other = thread(&conn, user_id, "Other").await;
    let order: i32 = conn
        .query_one(
            "INSERT INTO reading_orders (user_id, name) VALUES ($1, 'Arc') RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    for (thread_id, pos) in [(joined, 1), (other, 2)] {
        conn.execute(
            "INSERT INTO reading_order_items (reading_order_id, thread_id, position) VALUES ($1, $2, $3)",
            &[&order, &thread_id, &pos],
        )
        .await
        .unwrap();
    }

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "The Series 2", "comicvine_issue_id": 3100, "issue_number": "2",
                "comicvine_volume_id": "4050-4242", "reading_order_id": order
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let issue_two = body["issue_id"].as_i64().unwrap() as i32;
    assert_eq!(body["thread_id"], joined);
    // No second series thread was forked.
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 2);
    // Natural order: 1, 2, 3 with issue 3 shifted behind the new issue.
    let placed: Vec<(i32, String, i32)> = conn
        .query(
            "SELECT id, issue_number, position FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&joined],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(
        placed,
        vec![
            (issue_one, "1".to_owned(), 1),
            (issue_two, "2".to_owned(), 2),
            (issue_three, "3".to_owned(), 3)
        ]
    );
    // Counters, progress and next-unread re-derived.
    let row = conn
        .query_one(
            "SELECT total_issues, issues_remaining, next_unread_issue_id, reading_progress, \
                    status, queue_position \
             FROM threads WHERE id = $1",
            &[&joined],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, Option<i32>>(0), Some(3));
    assert_eq!(row.get::<_, Option<i32>>(1), Some(3));
    assert_eq!(row.get::<_, Option<i32>>(2), Some(issue_one));
    assert_eq!(row.get::<_, Option<String>>(3).as_deref(), Some("not_started"));
    assert_eq!(row.get::<_, String>(4), "active");
    assert_eq!(row.get::<_, i32>(5), 1, "queue position stays valid");
    // The imported issue carries its confirmed ComicVine identity.
    let mapped: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings \
             WHERE issue_id = $1 AND status = 'confirmed'",
            &[&issue_two],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapped, 1);
    // The join is journaled like every other thread-issue insertion.
    let events: i64 = conn
        .query_one(
            "SELECT count(*) FROM events WHERE type = 'issues_created' AND thread_id = $1",
            &[&joined],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(events, 1);
    // The joined thread's reading order membership moved to the end instead
    // of being duplicated (Python `apply_insert`: move, never re-insert).
    let memberships: Vec<(i32, i32)> = conn
        .query(
            "SELECT thread_id, position FROM reading_order_items \
             WHERE reading_order_id = $1 ORDER BY position",
            &[&order],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(memberships, vec![(other, 1), (joined, 3)]);
    assert_eq!(body["position"], 3);
    assert_eq!(body["total_items"], 2);
}

/// Importing an occupied issue number into the joined thread answers the
/// structured `issue_number_conflict` 409 and writes nothing.
#[tokio::test]
async fn import_issue_conflicts_on_an_occupied_number_in_the_joined_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impconflict").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let joined = thread(&conn, user_id, "Owned Series").await;
    let existing = issue(&conn, joined, "2", 1).await;
    confirm_series(&conn, joined, 4242).await;
    let threads_before: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Another 2", "comicvine_issue_id": 3200, "issue_number": "2",
                "comicvine_volume_id": 4242
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(body["detail"]["code"], "issue_number_conflict");
    assert_eq!(body["detail"]["thread_id"], joined);
    assert_eq!(body["detail"]["thread_title"], "Owned Series");
    assert_eq!(body["detail"]["issue_number"], "2");
    assert_eq!(body["detail"]["existing_issue_id"], existing);

    // Nothing was written: no second thread, no issue, no identity, no event.
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, threads_before);
    let issues: i64 = conn
        .query_one(
            "SELECT count(*) FROM issues WHERE thread_id = $1",
            &[&joined],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(issues, 1);
    let mappings: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE e.provider = 'comicvine' AND e.entity_type = 'issue' \
               AND e.external_id = '3200'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mappings, 0);
    let events: i64 = conn
        .query_one(
            "SELECT count(*) FROM events WHERE type = 'issues_created' AND thread_id = $1",
            &[&joined],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(events, 0);
}

/// A newly created import thread records the confirmed volume mapping so the
/// next issue of that volume joins it; two confirmed threads for one volume
/// stay a new-thread import rather than guessing, and a malformed volume id
/// is a validation error.
#[tokio::test]
async fn import_issue_records_the_series_mapping_for_new_threads() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impmap").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();

    // First import of volume 4242: a fresh thread that records the mapping.
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Fresh", "comicvine_issue_id": 3300, "issue_number": "1",
                "comicvine_volume_id": 4242
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let first = body["thread_id"].as_i64().unwrap() as i32;
    let mapping_thread: Option<i32> = conn
        .query_opt(
            "SELECT m.thread_id FROM thread_external_series_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE e.provider = 'comicvine' AND e.entity_type = 'series' \
               AND e.external_id = '4242' AND m.status = 'confirmed'",
            &[],
        )
        .await
        .unwrap()
        .map(|row| row.get(0));
    assert_eq!(mapping_thread, Some(first));

    // The next issue of the same volume joins the recorded thread.
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Fresh 2", "comicvine_issue_id": 3301, "issue_number": "2",
                "comicvine_volume_id": "4050-4242"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"], first);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1);
    let numbers: Vec<String> = conn
        .query(
            "SELECT issue_number FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&first],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(numbers, ["1", "2"]);

    // A malformed volume id is a validation error, not a new thread.
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Bad", "comicvine_issue_id": 3303, "comicvine_volume_id": "4050-abc"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert_eq!(body["detail"], "Validation failed");

    // Two confirmed threads for one volume: no guessing, still a new thread.
    let second = thread(&conn, user_id, "Another copy").await;
    confirm_series(&conn, second, 4242).await;
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Third copy", "comicvine_issue_id": 3302, "issue_number": "3",
                "comicvine_volume_id": 4242
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let third = body["thread_id"].as_i64().unwrap() as i32;
    assert_ne!(third, first);
    assert_ne!(third, second);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 3);
    let lone: Option<i32> = conn
        .query_opt(
            "SELECT id FROM issues WHERE thread_id = $1",
            &[&third],
        )
        .await
        .unwrap()
        .map(|row| row.get(0));
    assert!(lone.is_some(), "the new thread holds the imported issue");
}

/// Joining a completed thread reactivates it: the queue position returns to
/// the reader's active queue and the counters re-derive.
#[tokio::test]
async fn import_issue_reactivates_a_completed_joined_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impreopen").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let completed = thread(&conn, user_id, "Finished").await;
    let read_issue = issue(&conn, completed, "1", 1).await;
    conn.execute(
        "UPDATE issues SET status = 'read', read_at = now() WHERE id = $1",
        &[&read_issue],
    )
    .await
    .unwrap();
    conn.execute(
        "UPDATE threads SET status = 'completed', queue_position = 0, \
            total_issues = 1, issues_remaining = 0, next_unread_issue_id = NULL, \
            reading_progress = 'completed' WHERE id = $1",
        &[&completed],
    )
    .await
    .unwrap();
    confirm_series(&conn, completed, 4051).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Finished 2", "comicvine_issue_id": 3400, "issue_number": "2",
                "comicvine_volume_id": "4050-4051"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"], completed);
    let row = conn
        .query_one(
            "SELECT status, queue_position, total_issues, issues_remaining, \
                    next_unread_issue_id, reading_progress \
             FROM threads WHERE id = $1",
            &[&completed],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "active");
    assert!(
        row.get::<_, i32>(1) >= 1,
        "the reactivated thread is back in the queue"
    );
    assert_eq!(row.get::<_, Option<i32>>(2), Some(2));
    assert_eq!(row.get::<_, Option<i32>>(3), Some(1));
    assert_eq!(
        row.get::<_, Option<i32>>(4),
        Some(body["issue_id"].as_i64().unwrap() as i32)
    );
    assert_eq!(row.get::<_, Option<String>>(5).as_deref(), Some("in_progress"));
}

// ---------------------------------------------------------------------------
// Chunk E: series import and v2 import status.
// ---------------------------------------------------------------------------

fn roster_row(id: i64, number: &str, volume: i64) -> Value {
    json!({"id": id, "issue_number": number, "name": format!("Issue {number}"),
           "site_detail_url": format!("https://comicvine.gamespot.com/issue/4000-{id}/"),
           "volume": {"id": volume, "name": "Volume"}})
}

#[tokio::test]
async fn import_series_adopts_roster_and_reuses_on_retry() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-series").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();

    provider_ok(
        &state,
        json!({"results": {"id": 4242, "name": "The Series"}}),
    );
    provider_ok(
        &state,
        json!({"number_of_total_results": 3, "results": [
        roster_row(1001, "1", 4242), roster_row(1002, "2", 4242), roster_row(1003, "3", 4242)]}),
    );
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 4242, "already_read_count": 1})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["series_name"], "The Series");
    assert_eq!(body["thread_created"], true);
    assert_eq!(body["total_issues_in_series"], 3);
    assert_eq!(body["issues_adopted"], 3);
    assert_eq!(body["issues_skipped"], 0);
    assert_eq!(body["issues_conflict"], 0);
    let first = &body["issue_results"][0];
    assert_eq!(first["outcome"], "created");
    assert_eq!(first["hydration"], "not_attempted");
    assert_eq!(first["issue_number"], "1");
    let thread_id = body["thread_id"].as_i64().unwrap() as i32;
    let row = conn
        .query_one(
            "SELECT total_issues, issues_remaining, reading_progress, status, next_unread_issue_id \
             FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, Option<i32>>(0), Some(3));
    assert_eq!(row.get::<_, Option<i32>>(1), Some(2));
    assert_eq!(
        row.get::<_, Option<String>>(2).as_deref(),
        Some("in_progress")
    );
    assert_eq!(row.get::<_, String>(3), "active");
    let statuses: Vec<String> = conn
        .query(
            "SELECT status FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(statuses, ["read", "unread", "unread"]);
    let events: i64 = conn
        .query_one(
            "SELECT count(*) FROM events WHERE type = 'issues_created' AND thread_id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(events, 3);
    // Provider calls were made with the shared credential against ComicVine only.
    assert!(fake(&state)
        .calls()
        .iter()
        .all(|c| c.host == "comicvine.gamespot.com"));

    // Import-status now reports the thread.
    let (status, body) = send(
        &state,
        call(
            "GET",
            "/api/v2/comicvine/series/4242/import-status",
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["imported"], true);
    assert_eq!(body["thread_id"], thread_id);
    assert_eq!(body["issue_count"], 3);

    // Retry reuses the thread and every issue; a new roster entry is adopted.
    fake(&state).clear();
    provider_ok(
        &state,
        json!({"results": {"id": 4242, "name": "The Series"}}),
    );
    provider_ok(
        &state,
        json!({"number_of_total_results": 4, "results": [
        roster_row(1001, "1", 4242), roster_row(1002, "2", 4242), roster_row(1003, "3", 4242), roster_row(1004, "4", 4242)]}),
    );
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 4242})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_created"], false);
    assert_eq!(body["thread_id"], thread_id);
    assert_eq!(body["issues_adopted"], 1);
    assert_eq!(body["issues_skipped"], 3);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1);

    // A ComicVine issue already confirmed on another thread is a conflict, never moved.
    let other = thread(&conn, user_id, "Elsewhere").await;
    let elsewhere = issue(&conn, other, "1", 1).await;
    let (status, _) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{elsewhere}/identity:confirm"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 2001})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    fake(&state).clear();
    provider_ok(&state, json!({"results": {"id": 5151, "name": "Second"}}));
    provider_ok(
        &state,
        json!({"number_of_total_results": 1, "results": [roster_row(2001, "1", 5151)]}),
    );
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 5151})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["issues_conflict"], 1);
    assert_eq!(body["issue_results"][0]["outcome"], "conflict");
    assert_eq!(body["issue_results"][0]["issue_id"], elsewhere);
    assert_eq!(
        body["issue_results"][0]["conflict_detail"],
        format!("ComicVine issue 2001 is already confirmed on issue {elsewhere} of thread {other}")
    );
}

/// Imported issues report `needs_hydration` and recover through the explicit
/// synchronous `metadata:refresh` (Retry) path. No drain, enqueue, dispatch or
/// remap participates, and the awaited response persists the fetched credits.
#[tokio::test]
async fn import_worker_and_roll_issue_read_show_hydrated_creators() {
    let (state, token, csrf, _user_id, _guard) = setup_user("cvv2-5592-roll").await;
    set_key(true);
    provider_ok(
        &state,
        json!({"results": {"id": 5593, "name": "Roll Hydration"}}),
    );
    provider_ok(
        &state,
        json!({"number_of_total_results": 1, "results": [
            roster_row(92001, "1", 5593)
        ]}),
    );
    let (status, imported) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 5593})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{imported:?}");
    let issue_id = imported["issue_results"][0]["issue_id"]
        .as_i64()
        .expect("imported issue id");
    let intelligence_path = format!("/api/v2/issues/{issue_id}/comicvine");

    let (status, before) = send(&state, get(&intelligence_path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{before:?}");
    assert_eq!(before["metadata_status"], "needs_hydration");
    assert_eq!(before["creators"], json!([]));

    provider_ok(
        &state,
        json!({"results": {
            "id": 92001,
            "name": "Roll Hydration 1",
            "issue_number": "1",
            "cover_date": "2020-01-01",
            "store_date": "2020-01-02",
            "image": {"medium_url": "https://img.example/roll.jpg"},
            "volume": {"id": 5593, "name": "Roll Hydration"},
            "person_credits": [{"id": 77, "name": "Roll Writer", "role": "writer"}],
            "character_credits": [],
            "team_credits": [],
            "story_arc_credits": [],
            "date_last_updated": "2026-11-01 17:33:53"
        }}),
    );
    let retry_path = format!("/api/v2/comicvine/issues/{issue_id}/metadata:refresh");
    let (status, retried) = send(&state, call("POST", &retry_path, &token, &csrf, None)).await;
    assert_eq!(status, StatusCode::OK, "{retried:?}");
    assert_eq!(retried["refreshed"], true);
    // The confirmed external identity stores the numeric ComicVine issue id;
    // the `4000-` prefix belongs only to the provider URL.
    assert_eq!(retried["comicvine_issue_id"], "92001");

    let (status, after) = send(&state, get(&intelligence_path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{after:?}");
    assert_eq!(after["metadata_status"], "complete");
    assert_eq!(after["creators"].as_array().map(Vec::len), Some(1));
    assert_eq!(after["creators"][0]["creator_id"], 77);
    assert_eq!(after["creators"][0]["name"], "Roll Writer");
    assert_eq!(after["creators"][0]["roles"], json!(["writer"]));
    assert_eq!(after["related_creators"], json!([]));
    let related_path = format!("{intelligence_path}?include_related=true");
    let (status, discovery) = send(&state, get(&related_path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{discovery:?}");
    assert_eq!(discovery["creators"], after["creators"]);
    assert_eq!(discovery["related_creators"][0]["name"], "Roll Writer");
    let singular_calls = fake(&state)
        .calls()
        .iter()
        .filter(|call| call.path.starts_with("/api/issue/4000-92001/?"))
        .count();
    assert_eq!(
        singular_calls, 1,
        "the explicit synchronous Retry fetched the issue once"
    );
}

#[tokio::test]
async fn import_series_error_contract_and_reading_order() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-serr").await;
    let conn = state.pool.get().await.unwrap();
    let path = "/api/v2/comicvine/series:import";

    set_key(false);
    let (status, body) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 1})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body["detail"],
        json!({"code": "provider_unavailable", "message": "ComicVine is not configured on this server"})
    );

    set_key(true);
    // Unreachable provider (no canned response) -> 502 provider_failure.
    fake(&state).clear();
    let (status, body) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 1})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(body["detail"]["code"], "provider_failure");
    assert_eq!(
        body["detail"]["message"],
        "Failed to fetch ComicVine series: ComicVineError"
    );

    provider_ok(&state, json!({"results": {"id": 1, "name": "  "}}));
    let (status, body) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 1})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(
        body["detail"],
        json!({"code": "provider_failure", "message": "ComicVine series has no name"})
    );

    provider_ok(&state, json!({"results": {"id": 1, "name": "Empty"}}));
    provider_ok(&state, json!({"number_of_total_results": 0, "results": []}));
    let (status, body) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 1})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["detail"],
        json!({"code": "no_issues", "message": "ComicVine series has no issues"})
    );

    provider_ok(&state, json!({"results": {"id": 1, "name": "Two"}}));
    provider_ok(
        &state,
        json!({"number_of_total_results": 2, "results": [roster_row(11, "1", 1), roster_row(12, "2", 1)]}),
    );
    let (status, body) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 1, "already_read_count": 3})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["detail"]["code"], "invalid_already_read_count");
    assert_eq!(
        body["detail"]["message"],
        "already_read_count cannot exceed the series issue count (2)"
    );

    provider_ok(&state, json!({"results": {"id": 1, "name": "Two"}}));
    provider_ok(
        &state,
        json!({"number_of_total_results": 2, "results": [roster_row(11, "1", 1), roster_row(12, "2", 1)]}),
    );
    let (status, body) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 1, "reading_order_id": 99999})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["detail"], "Reading order 99999 not found");
    let none: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(none, 0, "failed imports must not leave a thread behind");

    // Reading-order placement with anchors.
    let order: i32 = conn
        .query_one(
            "INSERT INTO reading_orders (user_id, name) VALUES ($1, 'O') RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let a = thread(&conn, user_id, "A").await;
    conn.execute("INSERT INTO reading_order_items (reading_order_id, thread_id, position) VALUES ($1, $2, 1)", &[&order, &a])
        .await
        .unwrap();
    provider_ok(&state, json!({"results": {"id": 1, "name": "Two"}}));
    provider_ok(
        &state,
        json!({"number_of_total_results": 2, "results": [roster_row(11, "1", 1), roster_row(12, "2", 1)]}),
    );
    let (status, body) = send(
        &state,
        call("POST", path, &token, &csrf, Some(json!({"comicvine_volume_id": 1, "reading_order_id": order, "anchor_before_thread_id": a}))),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(
        (body["position"].as_i64(), body["total_items"].as_i64()),
        (Some(2), Some(2))
    );
}

#[tokio::test]
async fn import_series_orders_numbered_issues_naturally_and_marks_all_read() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-natural").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();
    provider_ok(&state, json!({"results": {"id": 77, "name": "Natural"}}));
    provider_ok(
        &state,
        json!({"number_of_total_results": 3, "results": [
        roster_row(31, "10", 77), roster_row(32, "2", 77), roster_row(33, "1", 77)]}),
    );
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 77, "already_read_count": 3})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let thread_id = body["thread_id"].as_i64().unwrap() as i32;
    let numbers: Vec<String> = conn
        .query(
            "SELECT issue_number FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(numbers, ["1", "2", "10"]);
    let row = conn
        .query_one("SELECT status, issues_remaining, reading_progress FROM threads WHERE id = $1 AND user_id = $2", &[&thread_id, &user_id])
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "completed");
    assert_eq!(row.get::<_, Option<i32>>(1), Some(0));
    assert_eq!(
        row.get::<_, Option<String>>(2).as_deref(),
        Some("completed")
    );
}

#[tokio::test]
async fn series_import_retry_into_a_reading_order_does_not_overcount_items() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-retrycount").await;
    set_key(true);
    let order: i32 = {
        let conn = state.pool.get().await.unwrap();
        let order: i32 = conn
            .query_one(
                "INSERT INTO reading_orders (user_id, name) VALUES ($1, 'O') RETURNING id",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        for n in 0..2 {
            let t = thread(&conn, user_id, &format!("T{n}")).await;
            conn.execute(
                "INSERT INTO reading_order_items (reading_order_id, thread_id, position) VALUES ($1, $2, $3)",
                &[&order, &t, &(n + 1)],
            )
            .await
            .unwrap();
        }
        order
    };
    let mut totals = Vec::new();
    for _ in 0..2 {
        provider_ok(&state, json!({"results": {"id": 1, "name": "Two"}}));
        provider_ok(
            &state,
            json!({"number_of_total_results": 2, "results": [roster_row(11, "1", 1), roster_row(12, "2", 1)]}),
        );
        let (status, body) = send(
            &state,
            call(
                "POST",
                "/api/v2/comicvine/series:import",
                &token,
                &csrf,
                Some(json!({"comicvine_volume_id": 1, "reading_order_id": order})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body:?}");
        totals.push(body["total_items"].as_i64().unwrap());
    }
    assert_eq!(totals, vec![3, 3], "retry moves the entry; it adds none");
}

/// Concurrent sibling writers: while one session holds the reader's queue
/// lock, `identity:confirm`, `issues:import` (twice) and the native
/// `DELETE /api/v2/issues/{id}` writer all wait on that same lock (none takes
/// a row lock first), then all complete once it is released: no deadlock, and
/// the two imports get distinct queue positions.
#[tokio::test]
async fn malformed_roster_pages_fail_instead_of_truncating_the_import() {
    let paged = PagedComicVine::new(88, 200, Some(100));
    let (state, token, csrf, user_id, _guard) = paged_state("cvv2-malformed", &paged).await;
    set_key(true);
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 88})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body:?}");
    assert_eq!(
        body["detail"],
        json!({"code": "provider_failure", "message": "Failed to fetch series issues: ComicVineError"})
    );
    let conn = state.pool.get().await.unwrap();
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 0, "a failed roster creates no thread or issues");
    drop(conn);
    let (status, body) = send(
        &state,
        call(
            "GET",
            "/api/v2/comicvine/series/88/issues?series_name=Named",
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["series_name"], "Named");
    assert_eq!(body["issues"], json!([]));
}

/// Golden values measured from the frozen Python request models (Pydantic v2
/// lax mode, `app/schemas/comicvine_resolution.py`): ints accept `"5"`, `5.0`
/// and `true`; confirm/replace ids have no `gt=0`; `field_name` and
/// `canonical_value` are unconstrained; `reason` is `max_length=500`; an
/// import `title` is bounded before `strip()`. Anything Python rejects is the
/// generic `{"detail": "Validation failed"}` 422.

#[tokio::test]
async fn series_import_routes_require_auth_csrf_and_use_the_validation_contract() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-series-contract").await;
    set_key(true);
    let path = "/api/v2/comicvine/series:import";
    let body = json!({"comicvine_volume_id": 1}).to_string();
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header("x-csrf-token", "pair")
        .header(header::COOKIE, "csrf_token=pair")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.clone()))
        .unwrap();
    assert_eq!(send(&state, request).await.0, StatusCode::UNAUTHORIZED);
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap();
    assert_eq!(send(&state, request).await.0, StatusCode::FORBIDDEN);
    let request = Request::builder()
        .method("GET")
        .uri("/api/v2/comicvine/series/1/import-status")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&state, request).await.0, StatusCode::UNAUTHORIZED);
    let expected = json!({"detail": "Validation failed"});
    for body in [
        json!({}),
        json!({"comicvine_volume_id": 0}),
        json!({"comicvine_volume_id": "x"}),
        json!({"comicvine_volume_id": 1, "already_read_count": -1}),
        json!({"comicvine_volume_id": 1, "reading_order_id": 0}),
        json!({"comicvine_volume_id": 1, "anchor_before_thread_id": 1.5}),
    ] {
        let (status, got) = send(
            &state,
            call("POST", path, &token, &csrf, Some(body.clone())),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {got:?}");
        assert_eq!(got, expected, "{body}");
    }
    for path in [
        "/api/v2/comicvine/series/abc/import-status",
        "/api/v2/comicvine/series/1.5/import-status",
    ] {
        let (status, got) = send(&state, get(path, &token, &csrf)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {got:?}");
        assert_eq!(got, expected, "{path}");
    }
    assert!(
        fake(&state).calls().is_empty(),
        "rejected requests never reach the provider"
    );
    // A volume nobody imported reports not imported.
    let (status, got) = send(
        &state,
        get("/api/v2/comicvine/series/77/import-status", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        got,
        json!({"comicvine_volume_id": 77, "imported": false, "thread_id": null, "series_name": null, "issue_count": null})
    );
}

/// Series import must see the provider's current roster (Python
/// `refresh=True`): a retry re-fetches the volume and roster instead of
/// reusing the cached browse payloads.
#[tokio::test]
async fn series_import_fetches_fresh_provider_payloads() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-series-fresh").await;
    set_key(true);
    // A browse warms the cache for the volume roster.
    provider_ok(
        &state,
        json!({"number_of_total_results": 1, "results": [roster_row(31, "1", 30)]}),
    );
    let (status, _) = send(
        &state,
        get(
            "/api/v2/comicvine/series/30/issues?series_name=Thirty",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let browsed = fake(&state).calls().len();
    provider_ok(&state, json!({"results": {"id": 30, "name": "Thirty"}}));
    provider_ok(
        &state,
        json!({"number_of_total_results": 2, "results": [roster_row(31, "1", 30), roster_row(32, "2", 30)]}),
    );
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 30})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(
        fake(&state).calls().len(),
        browsed + 2,
        "volume and roster fetched live"
    );
    assert_eq!(
        body["total_issues_in_series"], 2,
        "the fresh roster, not the cached one"
    );
}

/// Queue rows for a reused series import: one prior import, so the retry
/// takes `FOR UPDATE` on the existing thread and its issues.
async fn seed_imported_series(state: &Arc<AppState>, token: &str, csrf: &str, volume: i64) -> i32 {
    provider_ok(state, json!({"results": {"id": volume, "name": "Locked"}}));
    provider_ok(
        state,
        json!({"number_of_total_results": 1, "results": [roster_row(volume * 10 + 1, "1", volume)]}),
    );
    let (status, body) = send(
        state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            token,
            csrf,
            Some(json!({"comicvine_volume_id": volume})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    body["thread_id"].as_i64().unwrap() as i32
}

fn queue_series_retry(state: &Arc<AppState>, volume: i64) {
    provider_ok(state, json!({"results": {"id": volume, "name": "Locked"}}));
    provider_ok(
        state,
        json!({"number_of_total_results": 2, "results": [
            roster_row(volume * 10 + 1, "1", volume), roster_row(volume * 10 + 2, "2", volume)]}),
    );
}

/// Lock order for `series:import` (Greptile 4636390898, brief rule 8): the
/// reader's queue advisory lock is taken before any thread or issue row lock.
/// While the queue lock is held, the import is a `pg_locks` waiter and the
/// reused thread and issue rows are still lockable with `NOWAIT`.
#[tokio::test]
async fn series_import_takes_the_queue_lock_before_row_locks() {
    let (state, token, csrf, user_id, _guard) = setup_user_with("cvv2-series-lock", 4, None).await;
    set_key(true);
    let thread_id = seed_imported_series(&state, &token, &csrf, 61).await;
    queue_series_retry(&state, 61);
    let mut holder = state.pool.get().await.unwrap();
    let tx = hold_queue_lock(&mut holder, user_id).await;
    let pending = spawn_send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 61})),
        ),
    );
    wait_for_queue_lock_waiters(&tx, user_id, 1, &[&pending]).await;
    tx.query_one(
        "SELECT id FROM threads WHERE id = $1 FOR UPDATE NOWAIT",
        &[&thread_id],
    )
    .await
    .expect("series import locked the thread row before the queue lock");
    tx.query(
        "SELECT id FROM issues WHERE thread_id = $1 FOR UPDATE NOWAIT",
        &[&thread_id],
    )
    .await
    .expect("series import locked issue rows before the queue lock");
    tx.commit().await.unwrap();
    drop(holder);
    let (status, body) = pending.await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_created"], false);
    assert_eq!(body["issues_adopted"], 1);
}

/// `series:import` (reusing an existing thread) races sibling queue writers:
/// an issue import, an identity confirmation on the reused thread's issue and
/// a native issue delete all wait on the same queue lock, then every writer
/// completes with no deadlock and consistent counters.
#[tokio::test]
async fn series_import_serializes_with_sibling_queue_writers() {
    let (state, token, csrf, user_id, _guard) =
        setup_user_with("cvv2-series-siblings", 8, None).await;
    set_key(true);
    let thread_id = seed_imported_series(&state, &token, &csrf, 62).await;
    let (first_issue, deleted_issue) = {
        let conn = state.pool.get().await.unwrap();
        let first: i32 = conn
            .query_one(
                "SELECT id FROM issues WHERE thread_id = $1 ORDER BY position LIMIT 1",
                &[&thread_id],
            )
            .await
            .unwrap()
            .get(0);
        let other = thread(&conn, user_id, "Other").await;
        (first, issue(&conn, other, "1", 1).await)
    };
    queue_series_retry(&state, 62);
    let mut holder = state.pool.get().await.unwrap();
    let tx = hold_queue_lock(&mut holder, user_id).await;
    let series = spawn_send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 62})),
        ),
    );
    // The series import finishes its provider reads before it queues on the
    // lock, so the siblings below never consume its canned responses.
    wait_for_queue_lock_waiters(&tx, user_id, 1, &[&series]).await;
    let import = spawn_send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({"title": "Sibling", "comicvine_issue_id": 6299})),
        ),
    );
    let confirm = spawn_send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{first_issue}/identity:replace"),
            &token,
            &csrf,
            Some(json!({"comicvine_issue_id": 6298, "reason": "race"})),
        ),
    );
    let delete = spawn_send(
        &state,
        call(
            "DELETE",
            &format!("/api/v2/issues/{deleted_issue}"),
            &token,
            &csrf,
            None,
        ),
    );
    wait_for_queue_lock_waiters(&tx, user_id, 4, &[&series, &import, &confirm, &delete]).await;
    tx.commit().await.unwrap();
    drop(holder);
    let (status, body) = series.await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let (status, body) = import.await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let imported_thread = body["thread_id"].as_i64().unwrap() as i32;
    let (status, body) = confirm.await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, body) = delete.await.unwrap();
    assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");
    let conn = state.pool.get().await.unwrap();
    let row = conn
        .query_one(
            "SELECT t.total_issues, (SELECT count(*) FROM issues i WHERE i.thread_id = t.id)::int, \
                    t.queue_position \
             FROM threads t WHERE t.id = $1",
            &[&thread_id],
        )
        .await
        .unwrap();
    assert_eq!(
        row.get::<_, Option<i32>>(0),
        Some(row.get::<_, i32>(1)),
        "counters match rows"
    );
    let positions: Vec<i32> = conn
        .query(
            "SELECT queue_position FROM threads WHERE id = ANY($1)",
            &[&vec![thread_id, imported_thread]],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(positions.len(), 2);
    assert_ne!(
        positions[0], positions[1],
        "the import and the series thread do not share a slot"
    );
}

/// Golden responses captured from the frozen Python handler
/// (`app/api/comicvine_resolution.py::api_import_issue`, production error
/// handlers, disposable local Postgres) for the same requests in the same
/// order. Generated ids are normalized the same way on both sides: ids become
/// `<key>`, the seeded reading order is `$order`, and ids inside messages are
/// masked (Greptile 4638201496).
const IMPORT_ISSUE_GOLDEN: &str =
    include_str!("fixtures/comicvine/import_issue_python_golden.json");

fn golden_normalize(value: &Value, order: i32) -> Value {
    const ID_KEYS: [&str; 5] = [
        "thread_id",
        "issue_id",
        "external_identity_id",
        "existing_issue_id",
        "reading_order_id",
    ];
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| {
                    let normalized = match item.as_i64() {
                        Some(id) if key == "reading_order_id" && id == i64::from(order) => {
                            json!("$order")
                        }
                        Some(_) if ID_KEYS.contains(&key.as_str()) => json!(format!("<{key}>")),
                        _ => golden_normalize(item, order),
                    };
                    (key.clone(), normalized)
                })
                .collect(),
        ),
        Value::Array(items) => {
            Value::Array(items.iter().map(|v| golden_normalize(v, order)).collect())
        }
        Value::String(text) => {
            let mut text = text.clone();
            if let Some(at) = text.find("already exists as issue ") {
                text.truncate(at);
                text.push_str("already exists as issue <existing_issue_id>");
            }
            if text.starts_with("Reading order ") && text.ends_with(" not found") {
                text = "Reading order <reading_order_id> not found".to_owned();
            }
            Value::String(text)
        }
        other => other.clone(),
    }
}

fn golden_resolve(body: &Value, seeds: &std::collections::HashMap<&str, i32>) -> Value {
    match body {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), golden_resolve(item, seeds)))
                .collect(),
        ),
        Value::String(text) if text.starts_with('$') => json!(seeds[text.as_str()]),
        other => other.clone(),
    }
}

#[tokio::test]
async fn import_issue_matches_responses_captured_from_python() {
    let golden: Value = serde_json::from_str(IMPORT_ISSUE_GOLDEN).unwrap();
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-golden-import").await;
    // The frozen Python capture predates import hydration and has no provider
    // credential; the process-global key must not leak in from a prior test.
    set_key(false);
    let (other_token, other_csrf, _) = register_extra_user(&state, "cvv2-golden-other").await;
    let (order, a, b) = {
        let conn = state.pool.get().await.unwrap();
        let order: i32 = conn
            .query_one(
                "INSERT INTO reading_orders (user_id, name) VALUES ($1, 'Arc') RETURNING id",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        let mut threads = Vec::new();
        for (pos, title) in [(1, "A"), (2, "B")] {
            let id: i32 = conn
                .query_one(
                    "INSERT INTO threads (title, issues_remaining, total_issues, \
                     queue_position, status, user_id) VALUES ($1, 1, 1, $2, 'active', $3) \
                     RETURNING id",
                    &[&title, &pos, &user_id],
                )
                .await
                .unwrap()
                .get(0);
            conn.execute(
                "INSERT INTO reading_order_items (reading_order_id, thread_id, position) \
                 VALUES ($1, $2, $3)",
                &[&order, &id, &pos],
            )
            .await
            .unwrap();
            threads.push(id);
        }
        (order, threads[0], threads[1])
    };
    let seeds = std::collections::HashMap::from([("$order", order), ("$a", a), ("$b", b)]);
    let cases = golden["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 22, "every captured case is replayed");
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let body = golden_resolve(&case["body"], &seeds).to_string();
        let builder = Request::builder()
            .method("POST")
            .uri("/api/v2/comicvine/issues:import")
            .header(header::CONTENT_TYPE, "application/json");
        let builder = match case["actor"].as_str().unwrap() {
            "owner" | "other" => {
                let (token, csrf) = if case["actor"] == "owner" {
                    (&token, &csrf)
                } else {
                    (&other_token, &other_csrf)
                };
                builder
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header("x-csrf-token", csrf.as_str())
                    .header(header::COOKIE, format!("csrf_token={csrf}"))
            }
            "nocsrf" => builder.header(header::AUTHORIZATION, format!("Bearer {token}")),
            _ => builder
                .header("x-csrf-token", "pair")
                .header(header::COOKIE, "csrf_token=pair"),
        };
        let (status, response) = send(&state, builder.body(Body::from(body)).unwrap()).await;
        assert_eq!(
            status.as_u16() as i64,
            case["status"].as_i64().unwrap(),
            "{name}: {response:?}"
        );
        assert_eq!(
            golden_normalize(&response, order),
            case["response"],
            "{name}"
        );
        if status == StatusCode::CREATED {
            let conn = state.pool.get().await.unwrap();
            let row = conn
                .query_one(
                    "SELECT t.title, t.total_issues, t.issues_remaining, t.status, \
                     (t.queue_position = (SELECT max(queue_position) FROM threads WHERE user_id = t.user_id)), \
                     i.issue_number, i.position, i.status, \
                     (SELECT array_agg(thread_id ORDER BY position) FROM reading_order_items \
                      WHERE reading_order_id = $2) \
                     FROM issues i JOIN threads t ON t.id = i.thread_id WHERE i.id = $1",
                    &[&(response["issue_id"].as_i64().unwrap() as i32), &order],
                )
                .await
                .unwrap();
            let new_thread = response["thread_id"].as_i64().unwrap() as i32;
            let order_threads: Vec<String> = row
                .get::<_, Option<Vec<i32>>>(8)
                .unwrap_or_default()
                .into_iter()
                .map(|id| match id {
                    id if id == a => "$a".to_owned(),
                    id if id == b => "$b".to_owned(),
                    id if id == new_thread => "$new".to_owned(),
                    _ => "<other>".to_owned(),
                })
                .collect();
            let stored = json!({
                "title": row.get::<_, String>(0),
                "total_issues": row.get::<_, Option<i32>>(1),
                "issues_remaining": row.get::<_, i32>(2),
                "status": row.get::<_, String>(3),
                "at_tail": row.get::<_, Option<bool>>(4),
                "issue_number": row.get::<_, String>(5),
                "position": row.get::<_, i32>(6),
                "issue_status": row.get::<_, String>(7),
                "order_threads": order_threads,
            });
            assert_eq!(stored, case["stored"], "{name} stored rows");
        }
    }
}

/// Golden responses captured from the frozen Python handler
/// (`app/api/comicvine_resolution.py::api_import_series`, production error
/// handlers, a fake `ComicVineClient` serving each case's provider payloads,
/// disposable local Postgres), replayed in order against Rust with the same
/// provider payloads. Ids are normalized identically on both sides.
const IMPORT_SERIES_GOLDEN: &str =
    include_str!("fixtures/comicvine/import_series_python_golden.json");

fn series_golden_normalize(value: &Value, order: i32) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| {
                    let normalized = match item.as_i64() {
                        Some(id) if key == "reading_order_id" && id == i64::from(order) => {
                            json!("$order")
                        }
                        Some(_)
                            if matches!(
                                key.as_str(),
                                "thread_id" | "issue_id" | "reading_order_id"
                            ) =>
                        {
                            json!(format!("<{key}>"))
                        }
                        _ => series_golden_normalize(item, order),
                    };
                    (key.clone(), normalized)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|v| series_golden_normalize(v, order))
                .collect(),
        ),
        Value::String(text) => {
            let mut text = text.clone();
            if let Some(at) = text.find(" is already confirmed on issue ") {
                text.truncate(at);
                text.push_str(" is already confirmed on issue <issue_id> of thread <thread_id>");
            }
            if text.starts_with("Reading order ") && text.ends_with(" not found") {
                text = "Reading order <reading_order_id> not found".to_owned();
            }
            Value::String(text)
        }
        other => other.clone(),
    }
}

#[tokio::test]
async fn import_series_matches_responses_captured_from_python() {
    let golden: Value = serde_json::from_str(IMPORT_SERIES_GOLDEN).unwrap();
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-gs").await;
    let (other_token, other_csrf, _) = register_extra_user(&state, "cvv2-gso").await;
    let (order, a, b) = {
        let conn = state.pool.get().await.unwrap();
        let order: i32 = conn
            .query_one(
                "INSERT INTO reading_orders (user_id, name) VALUES ($1, 'Arc') RETURNING id",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        let mut threads = Vec::new();
        for (pos, title) in [(1, "A"), (2, "B")] {
            let id: i32 = conn
                .query_one(
                    "INSERT INTO threads (title, issues_remaining, total_issues, \
                     queue_position, status, user_id) VALUES ($1, 1, 1, $2, 'active', $3) \
                     RETURNING id",
                    &[&title, &pos, &user_id],
                )
                .await
                .unwrap()
                .get(0);
            conn.execute(
                "INSERT INTO reading_order_items (reading_order_id, thread_id, position) \
                 VALUES ($1, $2, $3)",
                &[&order, &id, &pos],
            )
            .await
            .unwrap();
            threads.push(id);
        }
        (order, threads[0], threads[1])
    };
    let seeds = std::collections::HashMap::from([("$order", order), ("$a", a), ("$b", b)]);
    let cases = golden["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 23, "every captured case is replayed");
    // Set once the Python duplicate reading-order row (see below) exists in
    // the captured state; later captured orders carry that extra row.
    let mut python_duplicate_row = false;
    for case in cases {
        let name = case["name"].as_str().unwrap();
        set_key(case["key"].as_bool().unwrap_or(true));
        fake(&state).clear();
        if let Some(provider) = case["provider"].as_object() {
            // "error" queues nothing: the fake fails closed like an unreachable provider.
            if let volume @ Value::Object(_) = &provider["volume"] {
                provider_ok(&state, volume.clone());
            }
            if let Some(rows) = provider.get("roster").and_then(Value::as_array) {
                provider_ok(
                    &state,
                    json!({"number_of_total_results": rows.len(), "results": rows}),
                );
            }
        }
        let body = golden_resolve(&case["body"], &seeds).to_string();
        let builder = Request::builder()
            .method("POST")
            .uri("/api/v2/comicvine/series:import")
            .header(header::CONTENT_TYPE, "application/json");
        let builder = match case["actor"].as_str().unwrap() {
            "owner" | "other" => {
                let (token, csrf) = if case["actor"] == "owner" {
                    (&token, &csrf)
                } else {
                    (&other_token, &other_csrf)
                };
                builder
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header("x-csrf-token", csrf.as_str())
                    .header(header::COOKIE, format!("csrf_token={csrf}"))
            }
            "nocsrf" => builder.header(header::AUTHORIZATION, format!("Bearer {token}")),
            _ => builder
                .header("x-csrf-token", "pair")
                .header(header::COOKIE, "csrf_token=pair"),
        };
        let (status, response) = send(&state, builder.body(Body::from(body)).unwrap()).await;
        let mut expected = case["response"].clone();
        let mut expected_stored = case["stored"].clone();
        if name == "into_reading_order_retry_does_not_overcount" {
            // Intentional fix (Greptile 4632556513): Python's retry appended a
            // second reading-order row for the same thread and reported 4
            // items. Rust moves the existing entry instead, so the order keeps
            // one row per thread and reports the real count.
            assert_eq!(
                expected["total_items"], 4,
                "golden still records the Python bug"
            );
            assert_eq!(
                expected_stored["order_threads"],
                json!(["$new", "$new", "$a", "$b"])
            );
            expected["total_items"] = json!(3);
            expected_stored["order_threads"] = json!(["$new", "$a", "$b"]);
            python_duplicate_row = true;
        } else if python_duplicate_row {
            if let Some(threads) = expected_stored["order_threads"].as_array_mut() {
                let duplicate = threads.iter().position(|t| t == "<other>").unwrap();
                threads.remove(duplicate);
            }
        }
        assert_eq!(
            status.as_u16() as i64,
            case["status"].as_i64().unwrap(),
            "{name}: {response:?}"
        );
        assert_eq!(
            series_golden_normalize(&response, order),
            expected,
            "{name}"
        );
        if status == StatusCode::CREATED {
            let thread_id = response["thread_id"].as_i64().unwrap() as i32;
            let conn = state.pool.get().await.unwrap();
            let row = conn
                .query_one(
                    "SELECT title, total_issues, issues_remaining, status, reading_progress, \
                     (SELECT position FROM issues WHERE id = t.next_unread_issue_id), \
                     (SELECT count(*) FROM events WHERE thread_id = t.id AND type = 'issues_created')::int, \
                     (SELECT count(*) FROM thread_external_series_mappings \
                       WHERE thread_id = t.id AND status = 'confirmed')::int, \
                     (SELECT array_agg(issue_number || '|' || position || '|' || status ORDER BY position, id) \
                        FROM issues WHERE thread_id = t.id), \
                     (SELECT array_agg(thread_id ORDER BY position) FROM reading_order_items \
                       WHERE reading_order_id = $2) \
                     FROM threads t WHERE t.id = $1",
                    &[&thread_id, &order],
                )
                .await
                .unwrap();
            let order_threads: Vec<String> = row
                .get::<_, Option<Vec<i32>>>(9)
                .unwrap_or_default()
                .into_iter()
                .map(|id| match id {
                    id if id == a => "$a".to_owned(),
                    id if id == b => "$b".to_owned(),
                    id if id == thread_id => "$new".to_owned(),
                    _ => "<other>".to_owned(),
                })
                .collect();
            let stored = json!({
                "title": row.get::<_, String>(0),
                "total_issues": row.get::<_, Option<i32>>(1),
                "issues_remaining": row.get::<_, i32>(2),
                "status": row.get::<_, String>(3),
                "reading_progress": row.get::<_, Option<String>>(4),
                "next_unread_position": row.get::<_, Option<i32>>(5),
                "created_events": row.get::<_, i32>(6),
                "series_mappings": row.get::<_, i32>(7),
                "issues": row.get::<_, Option<Vec<String>>>(8),
                "order_threads": order_threads,
            });
            assert_eq!(stored, expected_stored, "{name} stored rows");
        }
    }
}
