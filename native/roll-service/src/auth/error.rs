//! Authentication error types with Python-compatible HTTP statuses and details.

use axum::{http::StatusCode, response::IntoResponse};
use serde::Serialize;
use std::time::Instant;

/// Authentication failures. Messages are stable and contain no secrets.
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("Incorrect username or password")]
    InvalidCredentials,

    #[error("User not found")]
    UserNotFound,

    #[error("Username already registered")]
    UsernameExists,

    #[error("Email already registered")]
    EmailExists,

    #[error("Username or email already registered")]
    UserExists,

    #[error("Username cannot contain an '@' character.")]
    InvalidUsername,

    #[error("Sign in with your username, not your email.")]
    EmailLogin,

    #[error("Token has been revoked")]
    TokenRevoked,

    #[error("Invalid or expired token")]
    InvalidToken,

    #[error("Missing refresh token")]
    MissingRefreshToken,

    #[error("Invalid refresh token")]
    InvalidRefreshToken,

    #[error("Refresh token has been revoked")]
    RefreshTokenRevoked,

    #[error("User not found")]
    RefreshUserNotFound,

    #[error("Password changed; please sign in again.")]
    PasswordChanged,

    #[error("Invalid or expired reset request.")]
    InvalidResetToken,

    #[error("Password must be at least 6 characters.")]
    PasswordTooShort,

    #[error("Password must be at most 72 UTF-8 bytes.")]
    PasswordTooLong,

    #[error("Request validation failed")]
    Validation,

    #[error("Too many requests")]
    RateLimited,

    #[error("Internal server error")]
    InternalError,

    /// Database-unavailable 503. The payload is the `Retry-After` seconds
    /// derived when the underlying `ApiError` was constructed (#8293): the
    /// remaining recovery budget in the shared request deadline, never a
    /// fixed wait.
    #[error("Database temporarily unavailable. Please retry.")]
    Unavailable(u64),

    #[error("Database error")]
    DatabasePool(#[from] deadpool_postgres::PoolError),
    #[error("Database error")]
    DatabaseQuery(#[from] tokio_postgres::Error),
}

impl From<crate::ApiError> for AuthError {
    fn from(error: crate::ApiError) -> Self {
        match error {
            // #8293: carry the wait derived at `ApiError` construction through
            // the auth boundary, so an auth 503 never falls back to a fixed
            // value the client must outwait.
            crate::ApiError::DatabaseUnavailable { retry_after_seconds } => {
                AuthError::Unavailable(retry_after_seconds)
            }
            _ => AuthError::InternalError,
        }
    }
}

impl AuthError {
    /// The HTTP status and stable detail for this failure.
    pub fn status_and_detail(&self) -> (StatusCode, &'static str) {
        match self {
            AuthError::InvalidCredentials => {
                (StatusCode::UNAUTHORIZED, "Incorrect username or password")
            }
            AuthError::UserNotFound => (StatusCode::UNAUTHORIZED, "User not found"),
            AuthError::UsernameExists => (StatusCode::BAD_REQUEST, "Username already registered"),
            AuthError::EmailExists => (StatusCode::BAD_REQUEST, "Email already registered"),
            AuthError::UserExists => (
                StatusCode::BAD_REQUEST,
                "Username or email already registered",
            ),
            AuthError::InvalidUsername => (
                StatusCode::BAD_REQUEST,
                "Username cannot contain an '@' character.",
            ),
            AuthError::EmailLogin => (
                StatusCode::BAD_REQUEST,
                "Sign in with your username, not your email.",
            ),
            AuthError::TokenRevoked => (StatusCode::UNAUTHORIZED, "Token has been revoked"),
            AuthError::InvalidToken => (StatusCode::UNAUTHORIZED, "Invalid or expired token"),
            AuthError::MissingRefreshToken => (StatusCode::UNAUTHORIZED, "Missing refresh token"),
            AuthError::InvalidRefreshToken => (StatusCode::UNAUTHORIZED, "Invalid refresh token"),
            AuthError::RefreshTokenRevoked => {
                (StatusCode::UNAUTHORIZED, "Refresh token has been revoked")
            }
            AuthError::RefreshUserNotFound => (StatusCode::UNAUTHORIZED, "User not found"),
            AuthError::PasswordChanged => (
                StatusCode::UNAUTHORIZED,
                "Password changed; please sign in again.",
            ),
            AuthError::InvalidResetToken => {
                (StatusCode::BAD_REQUEST, "Invalid or expired reset request.")
            }
            AuthError::PasswordTooShort => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Password must be at least 6 characters.",
            ),
            AuthError::PasswordTooLong => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Password must be at most 72 UTF-8 bytes.",
            ),
            AuthError::Validation => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Request validation failed",
            ),
            AuthError::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "Too many requests"),
            AuthError::InternalError => {
                (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error")
            }
            AuthError::Unavailable(_) => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Database temporarily unavailable. Please retry.",
            ),
            AuthError::DatabasePool(_) | AuthError::DatabaseQuery(_) => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Database temporarily unavailable. Please retry.",
            ),
        }
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> axum::response::Response {
        let (status, detail) = self.status_and_detail();
        let mut response = (status, axum::Json(ErrorResponse { detail })).into_response();
        if status == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(
                axum::http::header::WWW_AUTHENTICATE,
                axum::http::HeaderValue::from_static("Bearer"),
            );
        }
        // #8293: a database-unavailable 503 carries a derived `Retry-After`,
        // never the old fixed 30. The wait derived at `ApiError` construction
        // survives the auth boundary; raw driver errors that bypass the
        // recovery mapping derive from the remaining request deadline the
        // same way the shared error boundary does.
        let retry_after = match &self {
            AuthError::Unavailable(retry_after_seconds) => Some(*retry_after_seconds),
            AuthError::DatabasePool(_) | AuthError::DatabaseQuery(_) => Some(
                crate::api_error::retry_after_seconds(
                    crate::request_deadline()
                        .map(|deadline| deadline.saturating_duration_since(Instant::now())),
                ),
            ),
            _ => None,
        };
        if let Some(retry_after) = retry_after {
            if let Ok(value) =
                axum::http::HeaderValue::from_str(&retry_after.to_string())
            {
                response.headers_mut().insert(axum::http::header::RETRY_AFTER, value);
            }
        }
        response
    }
}

/// Python-compatible error envelope.
#[derive(Serialize)]
pub struct ErrorResponse {
    pub detail: &'static str,
}

/// Result alias used by the authentication service.
pub type AuthResult<T> = Result<T, AuthError>;

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use std::time::Duration;

    /// #8293: an auth 503 carries the wait derived at `ApiError` construction
    /// instead of the old fixed 30. With 2.5s left in the request deadline the
    /// client is told to wait 3s (rounded up), landing its retry after the
    /// original deadline — the same derived value the shared error boundary
    /// emits, now surviving the auth boundary.
    #[tokio::test]
    async fn database_unavailable_503_carries_the_derived_retry_after() {
        let deadline = Instant::now() + Duration::from_millis(2_500);
        let response = crate::REQUEST_DEADLINE
            .scope(deadline, async {
                let error = AuthError::from(crate::ApiError::database_unavailable());
                error.into_response()
            })
            .await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let retry_after = response
            .headers()
            .get(axum::http::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok());
        assert_eq!(retry_after, Some("3"));
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let text = std::str::from_utf8(&body).unwrap();
        assert!(text.contains("Database temporarily unavailable"));
    }

    /// #8293: only the database-unavailable variants carry `Retry-After`.
    /// Other auth failures keep their statuses without the header.
    #[tokio::test]
    async fn other_auth_failures_do_not_carry_retry_after() {
        let response = AuthError::InternalError.into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(response.headers().get(axum::http::header::RETRY_AFTER).is_none());
    }
}
