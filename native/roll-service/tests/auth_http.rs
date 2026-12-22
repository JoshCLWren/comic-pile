#![allow(clippy::unwrap_used, clippy::expect_used)]
//! End-to-end HTTP regressions through the real mounted native auth router.
//!
//! These requests enter the production Axum router (middleware included) rather
//! than calling handlers directly, so CSRF exemptions, cookie paths, refresh
//! rotation and the recovery surface are exercised as deployed.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{
    auth::BackgroundTasks, config::Config, router, test_support, AppState,
};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

const SECRET: &str = "synthetic-auth-http-secret";

/// A recovery-delivery future captured by the test registrar.
type DeliveryFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Canonical database for one serialized test: DML-only role, Alembic schema.
async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = state(&url);
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    (state, guard)
}

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ))
}

fn post(path: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", "198.51.100.77")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value, Vec<String>) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect::<Vec<_>>();
    let body = to_bytes(response.into_body(), 8192).await.unwrap();
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, body, cookies)
}

// Assert the readable, root-scoped marker independently of the HttpOnly credential.
// The two expire together, including on rejected refresh or logout.
fn assert_session_cookie_pair(cookies: &[String], issued: bool) {
    let find = |prefix: &str| {
        cookies
            .iter()
            .find(|line| line.starts_with(prefix))
            .unwrap()
    };
    let hint = find("cp_session=");
    let refresh = find("refresh_token=");
    let attrs: Vec<_> = hint.split("; ").collect();
    assert_eq!(
        attrs[0],
        if issued {
            "cp_session=1"
        } else {
            "cp_session="
        }
    );
    assert!(attrs.contains(&"Path=/") && !attrs.contains(&"HttpOnly"));
    let ttl = attrs
        .iter()
        .find_map(|v| v.strip_prefix("Max-Age="))
        .unwrap();
    assert_eq!(ttl.parse::<i64>().unwrap() > 0, issued);
    assert!(refresh
        .split("; ")
        .any(|a| a.strip_prefix("Max-Age=") == Some(ttl)));
    if issued {
        assert!(refresh.split("; ").any(|a| a == "HttpOnly"));
    } else {
        assert_eq!(ttl, "0");
        assert_eq!(refresh.split(';').next(), Some("refresh_token="));
    }
}

#[tokio::test]
async fn mounted_native_auth_surface_round_trips_login_refresh_logout_and_recovery() {
    let (state, _db) = database().await;

    let (status, registered, _) = send(
        &state,
        post(
            "/api/v2/auth/register",
            serde_json::json!({
                "username": "http-reader",
                "email": "http-reader@example.com",
                "password": "correct-horse-battery"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{registered}");

    let (status, logged_in, cookies) = send(
        &state,
        post(
            "/api/v2/auth/login",
            serde_json::json!({"username": "http-reader", "password": "correct-horse-battery"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{logged_in}");
    assert_session_cookie_pair(&cookies, true);
    assert!(
        cookies
            .iter()
            .any(|cookie| cookie.starts_with("refresh_token=") && cookie.contains("Path=/api")),
        "live login must scope refresh to /api: {cookies:?}"
    );
    assert!(cookies
        .iter()
        .any(|cookie| cookie.starts_with("csrf_token=")));

    // P0 #4510: exercise rejected logins through the real HTTP router and
    // real PostgreSQL writes. The original cutover only tested a valid login.
    let mut rejection_details = Vec::new();
    for username in ["http-reader", "reader-that-does-not-exist"] {
        let (status, body, _) = send(
            &state,
            post(
                "/api/v2/auth/login",
                serde_json::json!({"username": username, "password": "incorrect-password"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        assert_eq!(body["detail"], "Incorrect username or password");
        rejection_details.push(body);
    }
    assert_eq!(rejection_details[0], rejection_details[1]);
    let inserted: i64 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM failed_login_attempts WHERE username IN ($1, $2)",
            &[&"http-reader", &"reader-that-does-not-exist"],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        inserted, 2,
        "both rejections must write persistent lockout records"
    );

    // Regression: an attacker-controlled forwarding header longer than the
    // varchar(45) production column must still produce the non-enumerating 401,
    // never the P0 500 class.
    let long_ip = format!("{}x", "198.51.100.250-".repeat(8));
    assert!(long_ip.len() > 45);
    let long_header_request = Request::builder()
        .method("POST")
        .uri("/api/v2/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", &long_ip)
        .body(Body::from(
            serde_json::json!({
                "username": "oversized-header-reader",
                "password": "incorrect-password"
            })
            .to_string(),
        ))
        .unwrap();
    let (status, body, _) = send(&state, long_header_request).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["detail"], "Incorrect username or password");
    let stored_ip_length: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT char_length(ip_address) FROM failed_login_attempts \
             WHERE username = $1",
            &[&"oversized-header-reader"],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        stored_ip_length <= 45,
        "failed-attempt IP must fit the production varchar(45) column, got {stored_ip_length}"
    );

    let refresh_token = logged_in["refresh_token"].as_str().unwrap().to_string();
    let access_token = logged_in["access_token"].as_str().unwrap().to_string();
    let csrf = cookies
        .iter()
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|rest| rest.split(';').next())
        .unwrap()
        .to_string();

    // The production client refreshes with the HttpOnly cookie and no body.
    // Exercise that exact transport, not only the body-token variant.
    let refresh_request = Request::builder()
        .method("POST")
        .uri("/api/v2/auth/refresh")
        .header(header::COOKIE, format!("refresh_token={refresh_token}"))
        .body(Body::empty())
        .unwrap();
    let (status, rotated, refreshed_cookies) = send(&state, refresh_request).await;
    assert_eq!(status, StatusCode::OK, "{rotated}");
    assert_ne!(rotated["refresh_token"], refresh_token);
    assert_session_cookie_pair(&refreshed_cookies, true);

    let (status, _, rejected_cookies) = send(
        &state,
        post(
            "/api/v2/auth/refresh",
            serde_json::json!({"refresh_token": refresh_token}),
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the live route must reject a replayed refresh token"
    );

    assert_session_cookie_pair(&rejected_cookies, false);

    let logout = Request::builder()
        .method("POST")
        .uri("/api/v2/auth/logout")
        .header(header::AUTHORIZATION, format!("Bearer {access_token}"))
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header("x-csrf-token", csrf.clone())
        .body(Body::empty())
        .unwrap();
    let (status, _, cleared) = send(&state, logout).await;
    assert_session_cookie_pair(&cleared, false);
    assert_eq!(status, StatusCode::OK);
    assert!(
        cleared
            .iter()
            .any(|cookie| cookie.starts_with("refresh_token=") && cookie.contains("Path=/api")),
        "logout must clear the same /api-scoped cookie: {cleared:?}"
    );

    let (status, acknowledgement, _) = send(
        &state,
        post(
            "/api/v2/auth/forgot-password",
            serde_json::json!({"email": "http-reader@example.com"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        acknowledgement["message"],
        "If an account exists, a reset link has been sent."
    );

    let (status, rejected, _) = send(
        &state,
        post(
            "/api/v2/auth/reset-password",
            serde_json::json!({"token": "not-a-real-token", "new_password": "brand-new-secret"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{rejected}");
    assert_eq!(rejected["detail"], "Invalid or expired reset request.");
}

#[tokio::test]
async fn forgot_password_registers_delivery_as_tracked_background_work() {
    let (state, _db) = database().await;

    let (status, registered_body, _) = send(
        &state,
        post(
            "/api/v2/auth/register",
            serde_json::json!({
                "username": "delivery-reader",
                "email": "delivery-reader@example.com",
                "password": "correct-horse-battery"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{registered_body}");

    // A bare `tokio::spawn` would bypass this registrar entirely; on Vercel the
    // invocation could then freeze before SMTP delivery finished.
    let registrations = Arc::new(AtomicUsize::new(0));
    let captured: Arc<Mutex<Option<DeliveryFuture>>> = Arc::new(Mutex::new(None));
    let handle = BackgroundTasks::new({
        let registrations = Arc::clone(&registrations);
        let captured = Arc::clone(&captured);
        move |future| {
            registrations.fetch_add(1, Ordering::SeqCst);
            *captured.lock().unwrap() = Some(future);
        }
    });

    let request = Request::builder()
        .method("POST")
        .uri("/api/v2/auth/forgot-password")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", "198.51.100.91")
        .extension(handle)
        .body(Body::from(
            serde_json::json!({"email": "delivery-reader@example.com"}).to_string(),
        ))
        .unwrap();
    let (status, acknowledgement, _) = send(&state, request).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        acknowledgement["message"],
        "If an account exists, a reset link has been sent."
    );
    assert_eq!(
        registrations.load(Ordering::SeqCst),
        1,
        "recovery delivery must be handed to tracked background work"
    );
    assert!(
        captured.lock().unwrap().is_some(),
        "the registered delivery future must be retained by the runtime registrar"
    );
}
