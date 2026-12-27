//! HTTP handlers for the Rust v2 first-party authentication endpoints.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use tokio::time::{Duration, Instant};
use utoipa_axum::router::OpenApiRouter;
use validator::Validate;

use crate::auth::{
    dto::{
        CsrfResponse, ForgotPasswordRequest, LoginRequest, LogoutResponse, PasswordResetResponse,
        RefreshTokenRequest, RegisterRequest, ResetPasswordRequest, TokenResponse, UserResponse,
    },
    error::{AuthError, AuthResult},
    identity::AuthenticatedUser,
    mailer,
    services::{AuthService, PasswordResetService},
    utils::{generate_csrf_token, get_client_ip, is_secure_request, token_digest},
    BackgroundTasks,
};
use crate::AppState;

const REFRESH_COOKIE: &str = "refresh_token";
const CSRF_COOKIE: &str = "csrf_token";
const SESSION_HINT_COOKIE: &str = "cp_session";
// The refresh cookie is scoped to /api so it is never attached to static
// assets, and set/clear must use the identical path or logout cannot remove it.
const REFRESH_COOKIE_PATH: &str = "/api";
const CSRF_COOKIE_PATH: &str = "/";
// The hint holds no credential and the SPA reads it from `/`, so it cannot be
// path-scoped like the HttpOnly refresh cookie it stands beside.
const SESSION_HINT_COOKIE_PATH: &str = "/";
const SESSION_HINT_VALUE: &str = "1";
const CSRF_COOKIE_MAX_AGE_SECONDS: i64 = 24 * 60 * 60;
const FORGOT_PASSWORD_MESSAGE: &str = "If an account exists, a reset link has been sent.";
const RESET_PASSWORD_MESSAGE: &str = "Password reset successfully.";
const RESET_PASSWORD_LIMIT_PER_MINUTE: usize = 5;
/// Hard cap on distinct limiter keys, so rotating an attacker-controlled
/// token/IP cannot grow this process-local map without bound.
const MAX_RATE_LIMIT_KEYS: usize = 4096;
/// Keys with no attempt inside this retention window are discarded during
/// pressure eviction.
const RATE_LIMIT_RETENTION: Duration = Duration::from_secs(60 * 60);

/// In-process request limiter. Keys are endpoint-scoped client IPs (or token
/// digests for refresh), never usernames, passwords or secrets.
#[derive(Default)]
struct RateLimiter {
    attempts: RwLock<HashMap<String, Vec<Instant>>>,
}

impl RateLimiter {
    fn check(&self, key: &str, limit: usize, window: Duration) -> Result<(), AuthError> {
        let now = Instant::now();
        let mut attempts = self.attempts.write().unwrap_or_else(|e| e.into_inner());
        if attempts.len() >= MAX_RATE_LIMIT_KEYS {
            attempts.retain(|_, entries| {
                entries.retain(|seen| now.duration_since(*seen) < RATE_LIMIT_RETENTION);
                !entries.is_empty()
            });
            // A sustained flood can still fill every key with fresh timestamps.
            // Resetting the counters is preferable to unbounded memory growth;
            // the database-backed username/IP lockout remains authoritative.
            if attempts.len() >= MAX_RATE_LIMIT_KEYS {
                attempts.clear();
            }
        }
        let entries = attempts.entry(key.to_string()).or_default();
        entries.retain(|seen| now.duration_since(*seen) < window);
        if entries.len() >= limit {
            return Err(AuthError::RateLimited);
        }
        entries.push(now);
        Ok(())
    }
}

fn limiter() -> &'static RateLimiter {
    static LIMITER: OnceLock<RateLimiter> = OnceLock::new();
    LIMITER.get_or_init(RateLimiter::default)
}

/// Decide whether in-process auth throttling is active.
///
/// Mirrors Python's `app/middleware/rate_limit.py::_should_enable_rate_limiting`
/// contract exactly: throttling is exempt only when the process is explicitly a
/// test environment (`TEST_ENVIRONMENT == "true"`) and the test run did not opt
/// back in with `ENABLE_RATE_LIMITING_IN_TESTS == "true"`. Production never sets
/// `TEST_ENVIRONMENT`, so this always returns `true` there and production
/// behavior is unchanged.
fn rate_limiting_enabled_for(
    test_environment: Option<&str>,
    enable_rate_limiting_in_tests: Option<&str>,
) -> bool {
    if test_environment != Some("true") {
        return true;
    }
    enable_rate_limiting_in_tests == Some("true")
}

fn rate_limiting_enabled() -> bool {
    let test_environment = std::env::var("TEST_ENVIRONMENT").ok();
    let enable_rate_limiting_in_tests = std::env::var("ENABLE_RATE_LIMITING_IN_TESTS").ok();
    rate_limiting_enabled_for(
        test_environment.as_deref(),
        enable_rate_limiting_in_tests.as_deref(),
    )
}

/// Apply the per-key request throttle unless the current process is a test
/// environment that did not explicitly opt in to rate limiting.
fn enforce_rate_limit(key: &str, limit: usize, window: Duration) -> Result<(), AuthError> {
    if !rate_limiting_enabled() {
        return Ok(());
    }
    limiter().check(key, limit, window)
}

fn client_ip(headers: &HeaderMap) -> String {
    get_client_ip(headers, None)
}

fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .map(str::trim)
        .find_map(|part| {
            part.strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('='))
        })
        .filter(|value| !value.is_empty())
}

fn cookie(
    name: &str,
    value: &str,
    path: &str,
    max_age: i64,
    http_only: bool,
    secure: bool,
) -> HeaderValue {
    let mut settings = format!("{name}={value}; Path={path}; Max-Age={max_age}; SameSite=Lax");
    if http_only {
        settings.push_str("; HttpOnly");
    }
    if secure {
        settings.push_str("; Secure");
    }
    #[allow(clippy::expect_used)]
    HeaderValue::from_str(&settings).expect("generated cookie value is header-safe")
}

fn cleared_cookie(name: &str, path: &str, secure: bool) -> HeaderValue {
    let mut settings = format!("{name}=; Path={path}; Max-Age=0; SameSite=Lax");
    if secure {
        settings.push_str("; Secure");
    }
    #[allow(clippy::expect_used)]
    HeaderValue::from_str(&settings).expect("static cookie value is header-safe")
}

fn cleared_refresh_cookie(secure: bool) -> HeaderValue {
    cleared_cookie(REFRESH_COOKIE, REFRESH_COOKIE_PATH, secure)
}

fn cleared_session_hint_cookie(secure: bool) -> HeaderValue {
    cleared_cookie(SESSION_HINT_COOKIE, SESSION_HINT_COOKIE_PATH, secure)
}

/// Clear both cookies that describe a session: the refresh credential and its
/// readable hint. Logout and a rejected refresh share this exact pair.
fn append_cleared_session_cookies(headers: &mut HeaderMap, secure: bool) {
    headers.append(header::SET_COOKIE, cleared_refresh_cookie(secure));
    headers.append(header::SET_COOKIE, cleared_session_hint_cookie(secure));
}

/// Append the refresh and double-submit CSRF cookies for a successful sign-in.
fn authentication_headers(
    headers: &HeaderMap,
    refresh_token: &str,
    refresh_max_age_seconds: i64,
) -> HeaderMap {
    let secure = is_secure_request(headers);
    let csrf_token = cookie_value(headers, CSRF_COOKIE)
        .map(str::to_owned)
        .unwrap_or_else(generate_csrf_token);
    let mut response_headers = HeaderMap::new();
    response_headers.append(
        header::SET_COOKIE,
        cookie(
            REFRESH_COOKIE,
            refresh_token,
            REFRESH_COOKIE_PATH,
            refresh_max_age_seconds,
            true,
            secure,
        ),
    );
    response_headers.append(
        header::SET_COOKIE,
        cookie(
            CSRF_COOKIE,
            &csrf_token,
            CSRF_COOKIE_PATH,
            CSRF_COOKIE_MAX_AGE_SECONDS,
            false,
            secure,
        ),
    );
    // Non-secret hint for the SPA: it lets a cold boot skip auth probes when
    // no session exists. The HttpOnly refresh cookie remains the only proof.
    response_headers.append(
        header::SET_COOKIE,
        cookie(
            SESSION_HINT_COOKIE,
            SESSION_HINT_VALUE,
            SESSION_HINT_COOKIE_PATH,
            refresh_max_age_seconds,
            false,
            secure,
        ),
    );
    response_headers
}

fn refresh_cookie_max_age_seconds(state: &AppState) -> i64 {
    state.refresh_token_expire_days * 24 * 60 * 60
}

/// Register a new first-party account.
#[utoipa::path(
    post,
    path = "/api/v2/auth/register",
    tag = "auth",
    operation_id = "auth_register",
    request_body = RegisterRequest,
    responses(
        (status = 200, description = "Account created; bearer tokens issued and the refresh cookie set", body = TokenResponse),
        (status = 400, description = "Username or email already registered or the username contains @; malformed JSON is plain text", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "A field failed validation, or the JSON body does not match the request schema (plain text)", body = crate::ErrorBody<'static>),
        (status = 429, description = "Rate limit exceeded", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
)]
pub async fn register(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(request): Json<RegisterRequest>,
) -> AuthResult<(HeaderMap, Json<TokenResponse>)> {
    request.validate().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        AuthError::Validation
    })?;
    let ip = client_ip(&headers);
    enforce_rate_limit(&format!("register:{ip}"), 5, Duration::from_secs(60))?;
    let refresh_max_age = refresh_cookie_max_age_seconds(&state);
    let tokens = AuthService::new(state).register(&request).await?;
    let response_headers = authentication_headers(&headers, &tokens.refresh_token, refresh_max_age);
    Ok((response_headers, Json(tokens)))
}

/// Authenticate an existing account.
#[utoipa::path(
    post,
    path = "/api/v2/auth/login",
    tag = "auth",
    operation_id = "auth_login",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Credentials accepted; bearer tokens issued and the refresh cookie set", body = TokenResponse),
        (status = 400, description = "Username field contained an email address; malformed JSON is plain text", body = crate::ErrorBody<'static>),
        (status = 401, description = "Incorrect username or password", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "A field failed validation, or the JSON body does not match the request schema (plain text)", body = crate::ErrorBody<'static>),
        (status = 429, description = "Rate limit exceeded", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
)]
pub async fn login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(request): Json<LoginRequest>,
) -> AuthResult<(HeaderMap, Json<TokenResponse>)> {
    request.validate().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        AuthError::Validation
    })?;
    let ip = client_ip(&headers);
    enforce_rate_limit(&format!("login:{ip}"), 5, Duration::from_secs(60))?;
    let refresh_max_age = refresh_cookie_max_age_seconds(&state);
    let tokens = AuthService::new(state).login(&request, &ip).await?;
    let response_headers = authentication_headers(&headers, &tokens.refresh_token, refresh_max_age);
    Ok((response_headers, Json(tokens)))
}

/// Rotate the refresh credential from the body or the HttpOnly cookie.
#[utoipa::path(
    post,
    path = "/api/v2/auth/refresh",
    tag = "auth",
    operation_id = "auth_refresh",
    request_body(content = Option<RefreshTokenRequest>, description = "Optional; the refresh cookie is used when the body is empty"),
    responses(
        (status = 200, description = "Refreshed bearer tokens issued and the refresh cookie rotated", body = TokenResponse),
        (status = 401, description = "Missing, invalid, revoked or stale refresh token; clears the refresh and session-hint cookies", body = crate::ErrorBody<'static>),
        (status = 429, description = "Rate limit exceeded", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
)]
pub async fn refresh(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    match rotate_refresh_token(state, &headers, body).await {
        Ok(response) => response.into_response(),
        Err(error) => {
            let unauthorized = error.status_and_detail().0 == StatusCode::UNAUTHORIZED;
            let mut response = error.into_response();
            if unauthorized {
                // A rejected refresh is terminal: drop the refresh credential
                // and the SPA's session hint so the next open probes nothing.
                append_cleared_session_cookies(response.headers_mut(), is_secure_request(&headers));
            }
            response
        }
    }
}

/// Rotate the refresh credential, leaving terminal cookie clearing to [`refresh`].
async fn rotate_refresh_token(
    state: Arc<AppState>,
    headers: &HeaderMap,
    body: axum::body::Bytes,
) -> AuthResult<(HeaderMap, Json<TokenResponse>)> {
    let body_token = if body.is_empty() {
        None
    } else {
        serde_json::from_slice::<RefreshTokenRequest>(&body)
            .ok()
            .map(|request| request.refresh_token)
    };
    let refresh_token = body_token
        .or_else(|| cookie_value(headers, REFRESH_COOKIE).map(str::to_owned))
        .ok_or(AuthError::MissingRefreshToken)?;
    enforce_rate_limit(
        &format!("refresh:{}", token_digest(&refresh_token)),
        20,
        Duration::from_secs(60),
    )?;
    let refresh_max_age = refresh_cookie_max_age_seconds(&state);
    let tokens = AuthService::new(state).refresh(&refresh_token).await?;
    let response_headers = authentication_headers(headers, &tokens.refresh_token, refresh_max_age);
    Ok((response_headers, Json(tokens)))
}

/// Revoke the presented access token and clear the refresh and hint cookies.
#[utoipa::path(
    post,
    path = "/api/v2/auth/logout",
    tag = "auth",
    operation_id = "auth_logout",
    responses(
        (status = 200, description = "Bearer token revoked when present and the refresh and hint cookies cleared", body = LogoutResponse),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
)]
pub async fn logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AuthResult<Response> {
    let access_token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, token)| scheme.eq_ignore_ascii_case("bearer") && !token.is_empty())
        .map(|(_, token)| token);
    if let Some(token) = access_token {
        AuthService::new(state).logout(token).await?;
    }
    let mut response_headers = HeaderMap::new();
    append_cleared_session_cookies(&mut response_headers, is_secure_request(&headers));
    Ok((
        StatusCode::OK,
        response_headers,
        Json(LogoutResponse {
            message: "Successfully logged out",
        }),
    )
        .into_response())
}

/// Issue or return a double-submit CSRF token.
#[utoipa::path(
    get,
    path = "/api/v2/auth/csrf",
    tag = "auth",
    operation_id = "auth_csrf",
    responses(
        (status = 200, description = "Double-submit CSRF token, also set as a readable cookie", body = CsrfResponse)
    ),
)]
pub async fn csrf(headers: HeaderMap) -> Response {
    let token = cookie_value(&headers, CSRF_COOKIE)
        .map(str::to_owned)
        .unwrap_or_else(generate_csrf_token);
    let mut response_headers = HeaderMap::new();
    response_headers.append(
        header::SET_COOKIE,
        cookie(
            CSRF_COOKIE,
            &token,
            CSRF_COOKIE_PATH,
            CSRF_COOKIE_MAX_AGE_SECONDS,
            false,
            is_secure_request(&headers),
        ),
    );
    (response_headers, Json(CsrfResponse { csrf_token: token })).into_response()
}

/// Begin an enumeration-safe password-recovery request and deliver the reset
/// link off the response path.
#[utoipa::path(
    post,
    path = "/api/v2/auth/forgot-password",
    tag = "auth",
    operation_id = "auth_forgot_password",
    request_body = ForgotPasswordRequest,
    responses(
        (status = 200, description = "Enumeration-safe acknowledgement", body = PasswordResetResponse),
        (status = 400, description = "Body is not valid JSON (plain text)"),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "A field failed validation, or the JSON body does not match the request schema (plain text)", body = crate::ErrorBody<'static>),
        (status = 429, description = "Rate limit exceeded", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
)]
pub async fn forgot_password(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    tasks: BackgroundTasks,
    Json(request): Json<ForgotPasswordRequest>,
) -> AuthResult<Json<PasswordResetResponse>> {
    request.validate().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        AuthError::Validation
    })?;
    let ip = client_ip(&headers);
    enforce_rate_limit(&format!("forgot:{ip}"), 3, Duration::from_secs(60))?;
    if let Some(delivery) = PasswordResetService::new(state)
        .begin_reset(&request.email)
        .await?
    {
        // Delivery never blocks the acknowledgement, so provider latency cannot
        // distinguish a known address from an unknown one. It is still
        // registered as tracked background work: a bare `tokio::spawn` would let
        // a serverless isolate freeze before SMTP completes.
        tasks.spawn(async move { mailer::deliver(delivery).await });
    }
    Ok(Json(PasswordResetResponse {
        message: FORGOT_PASSWORD_MESSAGE,
    }))
}

/// Complete a password reset and bump the credential epoch.
#[utoipa::path(
    post,
    path = "/api/v2/auth/reset-password",
    tag = "auth",
    operation_id = "auth_reset_password",
    request_body = ResetPasswordRequest,
    responses(
        (status = 200, description = "Password reset completed", body = PasswordResetResponse),
        (status = 400, description = "Invalid or expired reset request; malformed JSON is plain text", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "A field failed validation, or the JSON body does not match the request schema (plain text)", body = crate::ErrorBody<'static>),
        (status = 429, description = "Rate limit exceeded", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
)]
pub async fn reset_password(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(request): Json<ResetPasswordRequest>,
) -> AuthResult<Json<PasswordResetResponse>> {
    request.validate().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        AuthError::Validation
    })?;
    let ip = client_ip(&headers);
    enforce_rate_limit(
        &format!("reset:{ip}"),
        RESET_PASSWORD_LIMIT_PER_MINUTE,
        Duration::from_secs(60),
    )?;
    PasswordResetService::new(state)
        .complete_reset(&request.token, &request.new_password)
        .await?;
    Ok(Json(PasswordResetResponse {
        message: RESET_PASSWORD_MESSAGE,
    }))
}

/// Return the current authenticated account profile.
#[utoipa::path(
    get,
    path = "/api/v2/auth/me",
    tag = "auth",
    operation_id = "auth_me",
    responses(
        (status = 200, description = "Authenticated account profile", body = UserResponse),
        (status = 401, description = "Not authenticated or token invalid", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = [])),
)]
pub async fn me(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> AuthResult<Json<UserResponse>> {
    let user_info = AuthService::new(state).get_user_info(user.id()).await?;
    Ok(Json(user_info))
}

/// The auth operations, registered and documented from their handlers.
pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    // utoipa-axum registers one path per `routes!` call.
    OpenApiRouter::new()
        .routes(utoipa_axum::routes!(register))
        .routes(utoipa_axum::routes!(login))
        .routes(utoipa_axum::routes!(refresh))
        .routes(utoipa_axum::routes!(logout))
        .routes(utoipa_axum::routes!(csrf))
        .routes(utoipa_axum::routes!(me))
        .routes(utoipa_axum::routes!(forgot_password))
        .routes(utoipa_axum::routes!(reset_password))
}

#[cfg(test)]
mod contract_tests;

#[cfg(test)]
mod tests;
