#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Reader-day determinism and private conditional-cache regressions for
//! `GET /api/v2/creators/showcase` (#7517): one reader on one reader-local day
//! repeats the exhibition across fresh router/auth contexts, the response
//! carries `Cache-Control: private, max-age=<seconds to local midnight>` and a
//! weak ETag, and `If-None-Match` revalidates to 304. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[allow(dead_code)]
mod creators_showcase_support;

use axum::{
    body::Body,
    http::{header, HeaderValue, Request, StatusCode},
};
use creators_showcase_support::*;
use serde_json::Value;

const READER_TZ: &str = "America/Chicago";
const SHOWCASE: &str = "/api/v2/creators/showcase";

/// Authenticated showcase GET with the reader's day zone and an optional
/// conditional validator. The browser adds `If-None-Match` from its HTTP cache;
/// this harness supplies the same header explicitly.
fn showcase_request(
    token: &str,
    csrf: &str,
    timezone: Option<&str>,
    etag: Option<&str>,
) -> Request<Body> {
    let mut request = get(SHOWCASE, token, csrf);
    if let Some(timezone) = timezone {
        request.headers_mut().insert(
            "x-reader-timezone",
            HeaderValue::from_str(timezone).unwrap(),
        );
    }
    if let Some(etag) = etag {
        request
            .headers_mut()
            .insert(header::IF_NONE_MATCH, HeaderValue::from_str(etag).unwrap());
    }
    request
}

/// `max-age` seconds from a `private, max-age=<n>` response policy.
fn max_age(cache_control: &str) -> i64 {
    cache_control
        .strip_prefix("private, max-age=")
        .unwrap_or_else(|| panic!("unexpected Cache-Control: {cache_control}"))
        .parse()
        .unwrap()
}

#[tokio::test]
async fn showcase_repeats_one_reader_day_and_revalidates_privately() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-cache-day").await;
    let conn = state.pool.get().await.unwrap();
    seed_showcase(&conn, user_id).await;
    drop(conn);

    let (status, headers, body) = send_with_headers(
        &state,
        showcase_request(&token, &csrf, Some(READER_TZ), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    // A second request builds a fresh router and auth context: the day seed,
    // not process state, must reproduce the exhibition and its validator.
    let (second_status, second_headers, second_body) = send_with_headers(
        &state,
        showcase_request(&token, &csrf, Some(READER_TZ), None),
    )
    .await;
    assert_eq!(second_status, StatusCode::OK, "{second_body:?}");
    assert_eq!(
        body, second_body,
        "same reader and day repeat the exhibition"
    );
    let etag = headers[header::ETAG].clone();
    assert_eq!(
        etag,
        second_headers[header::ETAG],
        "the ETag repeats with the body"
    );
    assert!(
        etag.to_str().unwrap().starts_with("W/\""),
        "weak ETag like the shared cache boundary: {etag:?}"
    );

    let cache_control = headers[header::CACHE_CONTROL].to_str().unwrap();
    let seconds = max_age(cache_control);
    assert!(
        (0..=90_000).contains(&seconds),
        "bounded to a 25-hour DST day: {cache_control}"
    );
    // The boundary is the reader's local midnight, not UTC's.
    let conn = state.pool.get().await.unwrap();
    let expected: i64 = conn
        .query_one(
            "SELECT LEAST(90000, GREATEST(0, extract(epoch FROM
                (((now() AT TIME ZONE $1)::date + 1)::timestamp AT TIME ZONE $1)
                - now())))::bigint",
            &[&READER_TZ],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);
    assert!(
        (seconds - expected).abs() <= 10,
        "max-age {seconds} should be seconds to {READER_TZ} midnight {expected}"
    );

    let vary: Vec<&str> = headers
        .get_all(header::VARY)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
    assert!(
        vary.contains(&"X-Reader-Timezone"),
        "the day zone is part of the cache key: {vary:?}"
    );
    assert!(
        vary.contains(&"Authorization, Cookie"),
        "credentials stay part of the cache key: {vary:?}"
    );

    // Revalidation: the client's validator returns an empty 304 that keeps
    // the private policy and ETag instead of degrading to no-store.
    let (not_modified, conditional_headers, conditional_body) = send_with_headers(
        &state,
        showcase_request(&token, &csrf, Some(READER_TZ), Some(etag.to_str().unwrap())),
    )
    .await;
    assert_eq!(not_modified, StatusCode::NOT_MODIFIED);
    assert_eq!(conditional_headers[header::ETAG], etag);
    assert!(
        conditional_headers[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .starts_with("private, max-age="),
        "{conditional_headers:?}"
    );
    assert_eq!(conditional_body, Value::Null, "304 has no body");

    // A material reader change invalidates the cheap validator as well as
    // changing the representation, without a deployment or a new day.
    let conn = state.pool.get().await.unwrap();
    let updated = conn
        .execute(
            "UPDATE threads SET title = title || ' renamed' WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap();
    assert!(updated > 0);
    drop(conn);
    let (changed, changed_headers, changed_body) = send_with_headers(
        &state,
        showcase_request(&token, &csrf, Some(READER_TZ), Some(etag.to_str().unwrap())),
    )
    .await;
    assert_eq!(changed, StatusCode::OK);
    assert_ne!(changed_headers[header::ETAG], etag);
    assert_ne!(body, changed_body);
    assert!(changed_body.to_string().contains(" renamed"));

    // No zone header means UTC, the reader-stats default.
    let (utc_status, utc_headers, utc_body) =
        send_with_headers(&state, showcase_request(&token, &csrf, None, None)).await;
    assert_eq!(utc_status, StatusCode::OK, "{utc_body:?}");
    assert!(max_age(utc_headers[header::CACHE_CONTROL].to_str().unwrap()) >= 0);

    // A malformed zone is rejected instead of silently using the wrong day.
    let (bad_status, _, _) = send_with_headers(
        &state,
        showcase_request(&token, &csrf, Some("No/SuchZone"), None),
    )
    .await;
    assert_eq!(bad_status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn showcase_day_is_independent_per_reader() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("showcase-cache-a").await;
    let (token_b, csrf_b, _user_b) = register_extra_user(&state, "showcase-cache-b").await;
    let conn = state.pool.get().await.unwrap();
    seed_showcase(&conn, user_a).await;
    drop(conn);

    let (status_a1, headers_a1, body_a1) = send_with_headers(
        &state,
        showcase_request(&token_a, &csrf_a, Some(READER_TZ), None),
    )
    .await;
    assert_eq!(status_a1, StatusCode::OK, "{body_a1:?}");
    let (_, headers_a2, body_a2) = send_with_headers(
        &state,
        showcase_request(&token_a, &csrf_a, Some(READER_TZ), None),
    )
    .await;
    assert_eq!(body_a1, body_a2, "reader A repeats within the day");
    assert_eq!(headers_a1[header::ETAG], headers_a2[header::ETAG]);

    let (status_b1, headers_b1, body_b1) = send_with_headers(
        &state,
        showcase_request(&token_b, &csrf_b, Some(READER_TZ), None),
    )
    .await;
    assert_eq!(status_b1, StatusCode::OK, "{body_b1:?}");
    let (_, _, body_b2) = send_with_headers(
        &state,
        showcase_request(&token_b, &csrf_b, Some(READER_TZ), None),
    )
    .await;
    assert_eq!(body_b1, body_b2, "reader B repeats within the day");

    assert_ne!(body_a1, body_b1, "one reader's day never serves another");
    assert_ne!(
        headers_a1[header::ETAG],
        headers_b1[header::ETAG],
        "different readers carry different validators"
    );
}
