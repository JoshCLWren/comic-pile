//! Exercise the actual authenticated route, not a standalone ETag or timing test.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::FULL_LOADS;
use crate::{router, test_support, AppState};
use axum::{
    body::Body,
    http::{header, HeaderValue, Request, StatusCode},
    response::Response,
};
use std::sync::Arc;
use tower::ServiceExt;

async fn fetch(
    state: &Arc<AppState>,
    token: &str,
    etag: Option<&HeaderValue>,
    query: &str,
) -> Response {
    let mut r = Request::builder()
        .uri(format!("/api/v2/creators/showcase{query}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    if let Some(tag) = etag {
        r = r.header(header::IF_NONE_MATCH, tag);
    }
    router(state.clone())
        .oneshot(r.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn matching_showcase_validator_skips_full_load_but_not_auth_or_invalidation() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable Postgres");
    let _guard = test_support::reset_for_test(&state).await;
    let (token, _, user_id) = test_support::seeded_user::seed_user(&state, "showcase-fast-a").await;
    let (other, _, _) = test_support::seeded_user::seed_user(&state, "showcase-fast-b").await;
    let loads = || FULL_LOADS.with(|count| count.get());
    let before = loads();
    let first = fetch(&state, &token, None, "").await;
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(loads(), before + 1);
    let saved = first.headers()[header::ETAG].clone();
    let cached = fetch(&state, &token, Some(&saved), "").await;
    assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(cached.headers()[header::ETAG], saved);
    assert_eq!(
        loads(),
        before + 1,
        "matching validator must skip the full showcase read"
    );
    assert_eq!(
        fetch(&state, "invalid-token", Some(&saved), "")
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(loads(), before + 1);
    let foreign = fetch(&state, &other, Some(&saved), "").await;
    assert_eq!(foreign.status(), StatusCode::OK);
    assert_ne!(foreign.headers()[header::ETAG], saved);
    let alternate = fetch(&state, &token, Some(&saved), "?seed=123").await;
    assert_eq!(alternate.status(), StatusCode::OK);
    assert_ne!(alternate.headers()[header::ETAG], saved);
    let conn = state.pool.get().await.unwrap();
    conn.execute("INSERT INTO threads (title, issues_remaining, queue_position, status, user_id) VALUES ('New series', 0, 1, 'active', $1)", &[&user_id]).await.unwrap();
    drop(conn);
    let changed = fetch(&state, &token, Some(&saved), "").await;
    assert_eq!(changed.status(), StatusCode::OK);
    assert_ne!(changed.headers()[header::ETAG], saved);
    assert_eq!(loads(), before + 4);
}
