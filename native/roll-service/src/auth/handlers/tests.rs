//! Unit tests for the auth handlers: rate limiting, cookies and token flows.

use super::*;
use crate::auth::services::decode_claims;
use crate::auth::utils::{bcrypt_hash_calls, token_digest, verify_password};
use crate::config::Config;
use axum::body::Bytes;

#[test]
fn throttling_is_enabled_without_a_test_environment() {
    assert!(
        rate_limiting_enabled_for(None, None),
        "production (no TEST_ENVIRONMENT) must always throttle"
    );
    assert!(
        rate_limiting_enabled_for(None, Some("true")),
        "opting in only matters inside a test environment"
    );
}

#[test]
fn throttling_is_disabled_in_a_test_environment_by_default() {
    assert!(!rate_limiting_enabled_for(Some("true"), None));
    assert!(!rate_limiting_enabled_for(Some("true"), Some("false")));
}

#[test]
fn throttling_respects_explicit_opt_in_in_tests() {
    assert!(rate_limiting_enabled_for(Some("true"), Some("true")));
}

#[test]
fn throttling_is_enabled_when_the_test_environment_flag_is_false() {
    assert!(rate_limiting_enabled_for(Some("false"), None));
    assert!(rate_limiting_enabled_for(Some("false"), Some("true")));
}

#[test]
fn rate_limiter_caps_distinct_attacker_controlled_keys() {
    let limiter = RateLimiter::default();
    let over_cap = MAX_RATE_LIMIT_KEYS + 32;
    for index in 0..over_cap {
        limiter
            .check(&format!("refresh:{index}"), 20, Duration::from_secs(60))
            .unwrap();
    }
    let keys = limiter.attempts.read().unwrap().len();
    assert!(
        keys <= MAX_RATE_LIMIT_KEYS,
        "limiter must evict keys instead of growing without bound: {keys}"
    );
}

fn state(url: &str) -> Arc<AppState> {
    Arc::new(
        AppState::new(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.into()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-auth-test-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("1".into()),
                _ => None,
            })
            .unwrap(),
        )
        .unwrap(),
    )
}

/// Lock and reset the canonical Alembic schema for one serialized auth test.
///
/// Auth tests never silently skip: a missing disposable database is a hard
/// failure. The schema comes from the Alembic fixture, not from DDL here.
async fn canonical_auth_state() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = crate::test_support::database_url().await;
    let state = state(&url);
    let guard = crate::test_support::reset_for_test(&state).await;
    (state, guard)
}

fn json_headers(ip: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert("x-forwarded-for", HeaderValue::from_str(ip).unwrap());
    headers
}

#[tokio::test]
async fn register_login_refresh_logout_round_trip() {
    let (state, _db) = canonical_auth_state().await;
    let headers = json_headers("198.51.100.10");
    let register_request = RegisterRequest {
        username: "round-trip-reader".into(),
        email: "round-trip@example.com".into(),
        password: "correct-horse-battery".into(),
    };
    let (_, Json(created)) = register(
        State(state.clone()),
        headers.clone(),
        Json(register_request),
    )
    .await
    .unwrap();
    let claims = decode_claims(
        &created.access_token,
        b"synthetic-auth-test-secret",
        Some("access"),
    )
    .unwrap();
    assert_eq!(claims.sub, "round-trip-reader");
    assert_eq!(claims.token_type, "access");

    let connection = crate::db::checkout(&state).await.unwrap();
    let hash: String = connection
        .query_one(
            "SELECT password_hash FROM users WHERE username = $1",
            &[&"round-trip-reader"],
        )
        .await
        .unwrap()
        .get(0);
    assert!(verify_password("correct-horse-battery", &hash).unwrap());
    assert!(!verify_password("wrong-password", &hash).unwrap());
    drop(connection);

    let login_request = LoginRequest {
        username: "round-trip-reader".into(),
        password: "correct-horse-battery".into(),
    };
    let (login_headers, Json(logged_in)) =
        login(State(state.clone()), headers, Json(login_request))
            .await
            .unwrap();
    let set_cookies = login_headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>();
    assert!(set_cookies
        .iter()
        .any(|value| value.starts_with("refresh_token=")));
    assert!(
        set_cookies.iter().any(|value| value.contains("Path=/api")),
        "refresh cookie must be scoped to /api so logout can clear it"
    );
    assert!(set_cookies
        .iter()
        .any(|value| value.starts_with("csrf_token=")));
    let hint = set_cookies
        .iter()
        .find(|value| value.starts_with("cp_session="))
        .expect("login must set the readable session hint");
    assert!(hint.contains("Path=/"));
    assert!(hint.contains(&format!(
        "Max-Age={}",
        state.refresh_token_expire_days * 24 * 60 * 60
    )));
    assert!(
        !hint.contains("HttpOnly"),
        "the SPA must be able to read the hint"
    );

    let refresh_body = Bytes::from(
        serde_json::to_vec(&serde_json::json!({
            "refresh_token": logged_in.refresh_token
        }))
        .unwrap(),
    );
    let (refresh_headers, Json(rotated)) =
        rotate_refresh_token(state.clone(), &HeaderMap::new(), refresh_body)
            .await
            .unwrap();
    assert_ne!(rotated.refresh_token, logged_in.refresh_token);
    assert!(refresh_headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| value.starts_with("cp_session=1")));

    let replay = refresh(
        State(state.clone()),
        HeaderMap::new(),
        Bytes::from(
            serde_json::to_vec(&serde_json::json!({
                "refresh_token": logged_in.refresh_token
            }))
            .unwrap(),
        ),
    )
    .await;
    assert_eq!(
        replay.status(),
        StatusCode::UNAUTHORIZED,
        "a rotated refresh token must not be replayed"
    );
    let replayed_cookies = replay
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>();
    assert!(
        replayed_cookies
            .iter()
            .any(|value| value.starts_with("refresh_token=") && value.contains("Max-Age=0")),
        "a rejected refresh must clear the refresh cookie"
    );
    assert!(
        replayed_cookies
            .iter()
            .any(|value| value.starts_with("cp_session=") && value.contains("Max-Age=0")),
        "a rejected refresh must clear the session hint"
    );

    let mut authorization = HeaderMap::new();
    authorization.insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {}", rotated.access_token)).unwrap(),
    );
    let logout_response = logout(State(state.clone()), authorization).await.unwrap();
    let cleared = logout_response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>();
    assert!(
        cleared
            .iter()
            .any(|value| value.starts_with("refresh_token=") && value.contains("Path=/api")),
        "logout must clear the same /api-scoped refresh cookie that login set"
    );
    assert!(
        cleared
            .iter()
            .any(|value| value.starts_with("cp_session=") && value.contains("Max-Age=0")),
        "logout must clear the session hint"
    );
    assert!(
        crate::auth::authenticate(&state, &rotated.access_token)
            .await
            .is_err(),
        "logout must revoke the exact access token"
    );
}

#[tokio::test]
async fn failed_login_lockout_is_database_backed() {
    let (state, _db) = canonical_auth_state().await;
    let (_, Json(created)) = register(
        State(state.clone()),
        json_headers("198.51.100.20"),
        Json(RegisterRequest {
            username: "lockout-reader".into(),
            email: "lockout@example.com".into(),
            password: "correct-horse-battery".into(),
        }),
    )
    .await
    .unwrap();
    assert!(!created.access_token.is_empty());

    for attempt in 0..5 {
        let response = login(
            State(state.clone()),
            json_headers(&format!("198.51.100.{}", 30 + attempt)),
            Json(LoginRequest {
                username: "lockout-reader".into(),
                password: "wrong-password".into(),
            }),
        )
        .await;
        assert!(response.is_err());
    }
    let locked = login(
        State(state.clone()),
        json_headers("198.51.100.99"),
        Json(LoginRequest {
            username: "lockout-reader".into(),
            password: "correct-horse-battery".into(),
        }),
    )
    .await;
    assert!(
        locked.is_err(),
        "five recent failures must lock the username"
    );
}

#[tokio::test]
async fn password_recovery_is_enumeration_safe_and_rotates_credentials() {
    let (state, _db) = canonical_auth_state().await;
    let (_, Json(created)) = register(
        State(state.clone()),
        json_headers("198.51.100.40"),
        Json(RegisterRequest {
            username: "recovery-reader".into(),
            email: "recovery@example.com".into(),
            password: "correct-horse-battery".into(),
        }),
    )
    .await
    .unwrap();

    let service = PasswordResetService::new(state.clone());
    let acknowledgement = forgot_password(
        State(state.clone()),
        json_headers("198.51.100.39"),
        BackgroundTasks::default(),
        Json(ForgotPasswordRequest {
            email: "unknown@example.com".into(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(acknowledgement.0.message, FORGOT_PASSWORD_MESSAGE);
    assert!(
        service
            .begin_reset("unknown@example.com")
            .await
            .unwrap()
            .is_none(),
        "unknown email must not create or reveal a reset token"
    );
    let delivery = service
        .begin_reset("recovery@example.com")
        .await
        .unwrap()
        .expect("known email yields a delivery payload");
    assert_eq!(delivery.username, "recovery-reader");
    assert_eq!(delivery.recipient_email, "recovery@example.com");
    assert!(!delivery.token.is_empty());

    // A below-minimum attempt rolls the token consumption back, so the live
    // token remains usable for the corrected request.
    let too_short = reset_password(
        State(state.clone()),
        json_headers("198.51.100.43"),
        Json(ResetPasswordRequest {
            token: delivery.token.clone(),
            new_password: "short".into(),
        }),
    )
    .await;
    assert!(matches!(too_short, Err(AuthError::PasswordTooShort)));

    let reset = reset_password(
        State(state.clone()),
        json_headers("198.51.100.43"),
        Json(ResetPasswordRequest {
            token: delivery.token.clone(),
            new_password: "brand-new-secret".into(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(reset.0.message, "Password reset successfully.");

    let replay = reset_password(
        State(state.clone()),
        json_headers("198.51.100.43"),
        Json(ResetPasswordRequest {
            token: delivery.token,
            new_password: "another-secret".into(),
        }),
    )
    .await;
    assert!(
        matches!(replay, Err(AuthError::InvalidResetToken)),
        "a consumed reset token must not be replayable"
    );

    assert!(
        crate::auth::authenticate(&state, &created.access_token)
            .await
            .is_err(),
        "the credential epoch bump must invalidate existing access tokens"
    );
    assert!(login(
        State(state.clone()),
        json_headers("198.51.100.41"),
        Json(LoginRequest {
            username: "recovery-reader".into(),
            password: "correct-horse-battery".into(),
        }),
    )
    .await
    .is_err());
    assert!(login(
        State(state.clone()),
        json_headers("198.51.100.42"),
        Json(LoginRequest {
            username: "recovery-reader".into(),
            password: "brand-new-secret".into(),
        }),
    )
    .await
    .is_ok());
}

#[tokio::test]
async fn reset_rejects_garbage_tokens_without_paying_bcrypt_cost() {
    let (state, _db) = canonical_auth_state().await;
    let connection = crate::db::checkout(&state).await.unwrap();
    let user_id: i32 = connection
        .query_one(
            "INSERT INTO users (username, email, password_hash, password_changed_at, created_at) \
             VALUES ('reset-cost-reader', 'reset-cost@example.com', 'old-hash', \
                     NOW() - INTERVAL '1 day', NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    connection
        .execute(
            "INSERT INTO password_reset_tokens \
             (user_id, token_digest, expires_at, created_at) \
             VALUES ($1, $2, NOW() + INTERVAL '30 minutes', NOW())",
            &[&user_id, &token_digest("live-reset-token")],
        )
        .await
        .unwrap();
    drop(connection);

    let before = bcrypt_hash_calls();
    let rejected = PasswordResetService::new(state.clone())
        .complete_reset("anonymous-garbage-token", "brand-new-secret")
        .await;
    assert!(matches!(rejected, Err(AuthError::InvalidResetToken)));
    assert_eq!(
        bcrypt_hash_calls(),
        before,
        "an invalid reset token must be rejected before bcrypt hashing"
    );

    PasswordResetService::new(state.clone())
        .complete_reset("live-reset-token", "brand-new-secret")
        .await
        .expect("a live reset token must still rotate the password");
    assert_eq!(
        bcrypt_hash_calls(),
        before + 1,
        "a live reset token hashes the new password exactly once"
    );

    let connection = crate::db::checkout(&state).await.unwrap();
    let row = connection
        .query_one(
            "SELECT u.password_hash,
                    u.password_changed_at > NOW() - INTERVAL '1 minute',
                    t.used_at IS NOT NULL
             FROM users u JOIN password_reset_tokens t ON t.user_id = u.id
             WHERE u.id = $1 AND t.token_digest = $2",
            &[&user_id, &token_digest("live-reset-token")],
        )
        .await
        .unwrap();
    let hash: String = row.get(0);
    let epoch_bumped: bool = row.get(1);
    let consumed: bool = row.get(2);
    assert!(verify_password("brand-new-secret", &hash).unwrap());
    assert!(epoch_bumped, "a reset must bump the credential epoch");
    assert!(consumed, "a live reset token must be marked used");
}

#[tokio::test]
async fn reset_password_requests_are_rate_limited_per_client() {
    let (state, _db) = canonical_auth_state().await;
    let ip = "198.51.100.240";
    for _ in 0..RESET_PASSWORD_LIMIT_PER_MINUTE {
        let response = reset_password(
            State(state.clone()),
            json_headers(ip),
            Json(ResetPasswordRequest {
                token: "garbage-token".into(),
                new_password: "brand-new-secret".into(),
            }),
        )
        .await;
        assert!(matches!(response, Err(AuthError::InvalidResetToken)));
    }
    let limited = reset_password(
        State(state.clone()),
        json_headers(ip),
        Json(ResetPasswordRequest {
            token: "garbage-token".into(),
            new_password: "brand-new-secret".into(),
        }),
    )
    .await;
    assert!(
        matches!(limited, Err(AuthError::RateLimited)),
        "reset-password must reject requests beyond the per-client limit"
    );
}
