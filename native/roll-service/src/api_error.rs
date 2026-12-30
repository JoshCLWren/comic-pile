//! Typed JSON error boundary shared by every native handler.
//!
//! Moved out of `lib.rs` so the crate root stays thin; `crate::ApiError` and
//! `crate::error_kind` are re-exported from the crate root unchanged.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use std::time::{Duration, Instant};

/// Python-compatible JSON detail boundary; never serialize a dependency error.
///
/// Typed error taxonomy: behavior branches (Retry-After, deadlock retry) must
/// match on variants, never on message text (#4766). Construct with the
/// most specific variant; `Detail` is the explicit escape hatch for statuses
/// without a dedicated variant. The detail is owned so per-request validation
/// and lookup messages never leak memory through `'static` borrows. Static
/// messages still allocate on the error path, which is bounded by request
/// volume and always freed when the response is sent; it is cheaper than
/// leaking every dynamic message for the life of the process.
#[derive(Debug)]
pub enum ApiError {
    /// 503 with a derived `Retry-After` and the `database_unavailable`
    /// envelope. The value is the remaining recovery budget at construction
    /// (#8293), never a fixed wait.
    DatabaseUnavailable {
        /// Seconds a client should wait before retrying.
        retry_after_seconds: u64,
    },
    /// A PostgreSQL deadlock victim (`40P01`). Retryable by variant.
    DeadlockDetected,
    /// 503 request deadline was exceeded by the outer middleware.
    RequestTimeout,
    /// Generic 500 (internal/corrupt/projection failure).
    Internal(String),
    /// A PostgreSQL unique violation (`23505`). Retryable by variant.
    UniqueViolation,
    /// Generic 503 for statuses without a dedicated availability variant.
    ServiceUnavailable(String),
    /// 404.
    NotFound(String),
    /// 400.
    BadRequest(String),
    /// 401 (also emits `WWW-Authenticate: Bearer`).
    Unauthorized(String),
    /// 403.
    Forbidden(String),
    /// 409.
    Conflict(String),
    /// 422.
    Unprocessable(String),
    /// 405.
    MethodNotAllowed(String),
    /// Fallback: explicit status + detail for statuses without a variant.
    Detail {
        /// HTTP status to emit.
        status: StatusCode,
        /// Wire detail message.
        detail: String,
    },
    /// A FastAPI-style `HTTPException(detail=<object>)` response. Some clients
    /// decode `detail.code` / `detail.path` / `detail.issue_ids`, so the object
    /// must be emitted under `detail` rather than stringified into a message.
    StructuredDetail {
        /// HTTP status to emit.
        status: StatusCode,
        /// Text form used for `Display` and secret-free classification.
        message: String,
        /// Structured detail emitted verbatim as the `detail` value.
        detail: serde_json::Value,
    },
}

impl ApiError {
    /// Retryable database-availability error. Always the same variant so the
    /// `Retry-After` header survives message rewording. The wait is derived
    /// from the recovery budget still left in the shared request deadline
    /// (#8293): a client that waits it out retries after the original
    /// deadline would have passed, by which time a cold database has had the
    /// full window to wake, instead of waiting a fixed 30s.
    pub fn database_unavailable() -> Self {
        let remaining = crate::request_deadline()
            .map(|deadline| deadline.saturating_duration_since(Instant::now()));
        Self::DatabaseUnavailable {
            retry_after_seconds: retry_after_seconds(remaining),
        }
    }
    /// Explicit status + detail for statuses without a dedicated variant.
    pub fn with_status(status: StatusCode, detail: impl Into<String>) -> Self {
        Self::Detail {
            status,
            detail: detail.into(),
        }
    }

    /// Structured JSON detail emitted as `{"detail": <value>}`.
    ///
    /// The text form is taken from `detail.message` when present so logging and
    /// `Display` stay meaningful without leaking the whole payload.
    pub fn structured(status: StatusCode, detail: serde_json::Value) -> Self {
        let message = detail
            .get("message")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Structured validation error")
            .to_string();
        Self::StructuredDetail {
            status,
            message,
            detail,
        }
    }

    /// HTTP status for this error. Branches on the variant, never the message.
    pub fn status(&self) -> StatusCode {
        match self {
            ApiError::DatabaseUnavailable { .. } => StatusCode::SERVICE_UNAVAILABLE,
            ApiError::DeadlockDetected => StatusCode::INTERNAL_SERVER_ERROR,
            ApiError::RequestTimeout => StatusCode::SERVICE_UNAVAILABLE,
            ApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
            ApiError::UniqueViolation => StatusCode::INTERNAL_SERVER_ERROR,
            ApiError::ServiceUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            ApiError::NotFound(_) => StatusCode::NOT_FOUND,
            ApiError::BadRequest(_) => StatusCode::BAD_REQUEST,
            ApiError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            ApiError::Forbidden(_) => StatusCode::FORBIDDEN,
            ApiError::Conflict(_) => StatusCode::CONFLICT,
            ApiError::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            ApiError::MethodNotAllowed(_) => StatusCode::METHOD_NOT_ALLOWED,
            ApiError::Detail { status, .. } | ApiError::StructuredDetail { status, .. } => *status,
        }
    }

    /// Wire detail for this error. Stable strings are returned as `&'static`
    /// where the variant carries no payload; owned details borrow the payload.
    pub fn detail(&self) -> &str {
        match self {
            ApiError::DatabaseUnavailable { .. } => "Database temporarily unavailable",
            ApiError::DeadlockDetected => "Reading session deadlock",
            ApiError::RequestTimeout => "Request timed out",
            ApiError::UniqueViolation => "Internal Server Error",
            ApiError::Internal(detail)
            | ApiError::ServiceUnavailable(detail)
            | ApiError::NotFound(detail)
            | ApiError::BadRequest(detail)
            | ApiError::Unauthorized(detail)
            | ApiError::Forbidden(detail)
            | ApiError::Conflict(detail)
            | ApiError::Unprocessable(detail)
            | ApiError::MethodNotAllowed(detail) => detail.as_str(),
            ApiError::StructuredDetail { message, .. } => message.as_str(),
            ApiError::Detail { detail, .. } => detail.as_str(),
        }
    }

    /// Structured detail payload for FastAPI-style object errors, if any.
    pub fn structured_detail(&self) -> Option<&serde_json::Value> {
        match self {
            ApiError::StructuredDetail { detail, .. } => Some(detail),
            _ => None,
        }
    }

    /// True only for the `DatabaseUnavailable` variant (not message text).
    pub fn is_database_unavailable(&self) -> bool {
        matches!(self, ApiError::DatabaseUnavailable { .. })
    }

    /// True only for the `DeadlockDetected` variant (not message text).
    pub fn is_deadlock(&self) -> bool {
        matches!(self, ApiError::DeadlockDetected)
    }

    /// True only for the `UniqueViolation` variant (not message text).
    pub fn is_unique_violation(&self) -> bool {
        matches!(self, ApiError::UniqueViolation)
    }
}

/// Derived `Retry-After` for a database-unavailable 503 (#8293).
///
/// The wait is the recovery budget remaining in the shared request deadline,
/// rounded up to whole seconds and at least one second, capped by the
/// existing default request timeout so a long-deadline route never tells a
/// client to wait longer than an ordinary request window. Outside a request
/// task no remaining budget is known, so the minimum applies.
pub(crate) fn retry_after_seconds(remaining: Option<Duration>) -> u64 {
    let cap = crate::config::DEFAULT_REQUEST_TIMEOUT_MS / 1_000;
    remaining
        .map(|remaining| {
            remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0)
        })
        .unwrap_or(1)
        .clamp(1, cap)
}

/// Secret-free classification of an error being replaced by a mapped error.
///
/// Logging the `Debug` of a replaced error can carry credential-bearing input
/// (validated password and token values, provider URIs with `api_key`, database
/// URLs, SQL). Log only the error's type name, never its message or payload.
pub fn error_kind<T: ?Sized>(_: &T) -> &'static str {
    std::any::type_name::<T>()
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.detail())
    }
}

impl std::error::Error for ApiError {}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ErrorBody<'a> {
    detail: &'a str,
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let ApiError::DatabaseUnavailable {
            retry_after_seconds,
        } = self
        {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [("Retry-After", retry_after_seconds.to_string())],
                Json(serde_json::json!({"error": {
                    "code": "database_unavailable",
                    "message": "Database temporarily unavailable. Please retry.",
                    "status": "SERVICE_UNAVAILABLE"
                }})),
            )
                .into_response();
        }
        let status = self.status();
        let mut response = match self {
            ApiError::StructuredDetail { detail, .. } => {
                (status, Json(serde_json::json!({ "detail": detail }))).into_response()
            }
            other => {
                let detail_owned = other.detail().to_string();
                (
                    status,
                    Json(ErrorBody {
                        detail: &detail_owned,
                    }),
                )
                    .into_response()
            }
        };
        if status == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(
                axum::http::header::WWW_AUTHENTICATE,
                axum::http::HeaderValue::from_static("Bearer"),
            );
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    #[test]
    fn api_error_variants_carry_typed_status_and_detail() {
        let cases = [
            (
                ApiError::database_unavailable(),
                StatusCode::SERVICE_UNAVAILABLE,
                "Database temporarily unavailable",
            ),
            (
                ApiError::DeadlockDetected,
                StatusCode::INTERNAL_SERVER_ERROR,
                "Reading session deadlock",
            ),
            (
                ApiError::RequestTimeout,
                StatusCode::SERVICE_UNAVAILABLE,
                "Request timed out",
            ),
            (
                ApiError::Internal("boom".to_string()),
                StatusCode::INTERNAL_SERVER_ERROR,
                "boom",
            ),
            (
                ApiError::NotFound("gone".to_string()),
                StatusCode::NOT_FOUND,
                "gone",
            ),
            (
                ApiError::BadRequest("bad".to_string()),
                StatusCode::BAD_REQUEST,
                "bad",
            ),
            (
                ApiError::Unauthorized("no".to_string()),
                StatusCode::UNAUTHORIZED,
                "no",
            ),
            (
                ApiError::Forbidden("stop".to_string()),
                StatusCode::FORBIDDEN,
                "stop",
            ),
            (
                ApiError::Conflict("clash".to_string()),
                StatusCode::CONFLICT,
                "clash",
            ),
            (
                ApiError::Unprocessable("bad shape".to_string()),
                StatusCode::UNPROCESSABLE_ENTITY,
                "bad shape",
            ),
            (
                ApiError::MethodNotAllowed("nope".to_string()),
                StatusCode::METHOD_NOT_ALLOWED,
                "nope",
            ),
            (
                ApiError::ServiceUnavailable("down".to_string()),
                StatusCode::SERVICE_UNAVAILABLE,
                "down",
            ),
            (
                ApiError::Detail {
                    status: StatusCode::TOO_MANY_REQUESTS,
                    detail: "slow down".to_string(),
                },
                StatusCode::TOO_MANY_REQUESTS,
                "slow down",
            ),
        ];
        for (error, status, detail) in cases {
            assert_eq!(error.status(), status);
            assert_eq!(error.detail(), detail);
        }
    }

    #[test]
    fn api_error_behavior_branches_on_variant_not_message_text() {
        // Rewording a message must not change behavior. Only the dedicated
        // variants are database-unavailable or deadlock; other variants that
        // happen to carry the same text (or 503/500 statuses) are neither.
        assert!(ApiError::database_unavailable().is_database_unavailable());
        assert!(
            !ApiError::Internal("Database temporarily unavailable".to_string())
                .is_database_unavailable()
        );
        assert!(
            !ApiError::ServiceUnavailable("Database temporarily unavailable".to_string())
                .is_database_unavailable()
        );
        assert!(
            !ApiError::NotFound("Database temporarily unavailable".to_string())
                .is_database_unavailable()
        );

        assert!(ApiError::DeadlockDetected.is_deadlock());
        assert!(!ApiError::Internal("Reading session deadlock".to_string()).is_deadlock());
        assert!(
            !ApiError::Internal("Reading session deadlock".to_string()).is_database_unavailable()
        );

        // RequestTimeout is not conflated with DatabaseUnavailable.
        assert!(!ApiError::RequestTimeout.is_database_unavailable());
        assert_eq!(
            ApiError::RequestTimeout.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn database_unavailable_response_keeps_retry_after_and_wire_body() {
        // #8293: the header is derived from the remaining recovery budget,
        // not fixed at 30. With 2.5s left in the request deadline the client
        // is told to wait 3s (rounded up), landing its retry after the
        // original deadline.
        let deadline = Instant::now() + Duration::from_millis(2_500);
        let response = crate::REQUEST_DEADLINE
            .scope(deadline, async {
                ApiError::database_unavailable().into_response()
            })
            .await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let retry_after = response
            .headers()
            .get("Retry-After")
            .and_then(|value| value.to_str().ok());
        assert_eq!(retry_after, Some("3"));
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let text = std::str::from_utf8(&body).unwrap();
        assert!(text.contains("\"code\":\"database_unavailable\""));
        assert!(text.contains("Database temporarily unavailable. Please retry."));
    }

    #[test]
    fn retry_after_is_derived_from_the_remaining_recovery_budget() {
        // #8293: remaining budget in, whole seconds out. Exhausted or
        // unknown budgets still ask for a one-second wait; a long-deadline
        // route is capped by the existing default request timeout instead
        // of the old fixed 30.
        assert_eq!(retry_after_seconds(None), 1);
        assert_eq!(retry_after_seconds(Some(Duration::ZERO)), 1);
        assert_eq!(retry_after_seconds(Some(Duration::from_millis(400))), 1);
        assert_eq!(retry_after_seconds(Some(Duration::from_secs(4))), 4);
        assert_eq!(retry_after_seconds(Some(Duration::from_millis(4_001))), 5);
        assert_eq!(
            retry_after_seconds(Some(Duration::from_secs(120))),
            crate::config::DEFAULT_REQUEST_TIMEOUT_MS / 1_000
        );
    }

    #[tokio::test]
    async fn non_database_503_does_not_get_retry_after() {
        let response = ApiError::RequestTimeout.into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(response.headers().get("Retry-After").is_none());
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        assert_eq!(&body[..], b"{\"detail\":\"Request timed out\"}");
    }

    #[tokio::test]
    async fn unauthorized_keeps_wire_body_and_bearer_challenge() {
        let response = ApiError::Unauthorized("User not found".to_string()).into_response();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let challenge = response
            .headers()
            .get(axum::http::header::WWW_AUTHENTICATE)
            .and_then(|value| value.to_str().ok());
        assert_eq!(challenge, Some("Bearer"));
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        assert_eq!(&body[..], b"{\"detail\":\"User not found\"}");
    }
}

