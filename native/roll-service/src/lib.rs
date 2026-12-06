//! Native Roll service with authenticated GET bootstrap and owner-scoped PostgreSQL access.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
pub mod activity;
pub mod auth;
pub mod bootstrap;
pub mod bug_reports;
pub mod bug_reports_create;
pub mod catalog_commit;
pub mod catalog_series_mapping_preview;
pub mod cbl_catalog;
pub mod cbl_ingest;
pub mod cbl_sources_v2;
pub mod comicvine_issue;
pub mod comicvine_limits;
pub mod comicvine_matching;
pub mod comicvine_provider;
pub mod comicvine_resolution;
pub mod comicvine_v2;
pub mod config;
pub mod continuity_plans;
pub mod continuity_plans_project_preview;
pub mod continuity_rules;
pub mod creators;
pub mod creators_v2;
pub mod cron_auth;
pub mod custom_cbl;
pub mod db;
pub mod demo;
pub mod dependencies;
pub mod dependency_groups;
pub mod dice_api;
pub mod dice_mutation;
pub mod dice_state;
pub mod dismiss_pending;
pub mod factory_github_artifact;
pub mod factory_github_oauth;
pub mod factory_github_runs;
pub mod frontier_audit;
pub mod http_cache;
pub(crate) mod issue_cover;
pub mod issue_duplicate_reconciliation;
pub mod issue_handler;
pub mod issue_identity;
pub mod issue_identity_adoption_preview;
pub mod issue_identity_cbl_reading_graph_preview;
pub mod issue_mutation;
pub mod issue_read;
pub mod issue_read_state;
pub mod issue_service;
pub mod legacy_dependencies;
pub mod library_search;
pub mod metrics;
pub mod openapi;
pub mod option_inputs;
pub mod outbound;
pub(crate) mod plan_rule_compiler;
pub mod preferences;
mod preview_validation;
pub(crate) mod python_text;
pub mod queue;
pub mod queue_exclusions;
pub mod reader_context;
pub mod reader_stats;
pub mod reading_blocker_projection;
pub mod reading_boundary;
pub mod reading_constraints;
pub mod reading_eligibility;
pub mod reading_graph;
pub mod reading_inputs;
pub mod reading_list;
pub mod reading_list_replacement;
pub mod reading_mode;
pub mod reading_orders;
pub mod reading_plan_reader;
pub mod reading_plan_recovery;
pub(crate) mod reading_plan_repair;
pub mod reading_plan_sync;
pub(crate) mod reading_preview_eval;
pub mod reading_session;
pub mod recommendation_explanation;
pub mod releases;
mod request_timeout;
pub mod roll_exclusions;
pub mod roll_offer;
pub mod roll_pool;
pub mod roll_reset;
pub mod roll_resources;
pub mod roll_switch_prerequisite;
pub mod roll_v1_openapi;
pub mod routes;
pub mod same_path_openapi;
mod session_bandwidth;
pub mod session_details;
pub mod session_history;
pub mod session_list;
pub mod story_arc_groups;
pub mod tags;
pub mod taste_discoveries;
pub mod thread_eligibility;
pub mod thread_issues;
pub mod thread_lifecycle;
pub mod thread_ordering;
pub mod thread_validation;
pub mod threads;
pub mod threads_maintenance;
pub mod threads_v1_openapi;
pub mod threads_v2;
pub mod undo_apply;
pub mod undo_snapshots;

/// Test scaffolding shared by unit and integration tests; nothing runs unless called.
pub mod test_support;
use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use config::{Config, ConfigError, JwtSecret};
use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod, Runtime, Timeouts};
use postgres_native_tls::MakeTlsConnector;
use request_timeout::request_timeout_for;
use serde::Serialize;
use std::{
    future::{Future, IntoFuture},
    sync::Arc,
    time::{Duration, Instant},
};
/// Runtime dependencies. Never log this state or its credentials.
pub struct AppState {
    pub pool: Pool,
    pub jwt_secret: JwtSecret,
    pub preview_token_secret: String,
    pub request_timeout: Duration,
    pub access_token_expire_minutes: i64,
    pub refresh_token_expire_days: i64,
    /// Deployment environment; used for environment-aware error sanitization
    /// (e.g. validation details are omitted in production).
    pub environment: config::Environment,
    /// Validate a checked-out socket with a read-only probe before a handler can
    /// use it, replacing one that cannot carry a statement (#4732).
    ///
    /// Production always enables this. The regression suite disables it to prove
    /// the first-statement failure it prevents; no environment variable can.
    pub connection_recovery: bool,
    /// Outbound HTTPS seam (GitHub issue creation, ComicVine). Production
    /// installs the real client; test builds/environments install a recording
    /// fake that never opens a socket, so no test can reach the network
    /// (#5339). See [`outbound`].
    pub outbound: Arc<dyn outbound::OutboundHttp>,
    /// Cache, rolling budget and cooldown for browser-called ComicVine routes.
    pub comicvine_limits: comicvine_limits::ComicVineLimits,
}
impl AppState {
    /// Construct a lazy bounded pool; health/startup never checks out a database connection.
    ///
    /// Production uses [`RecyclingMethod::Fast`] and relies on [`db::checkout`]'s bounded
    /// read-only probe for validation so reused connections are checked exactly once (#4732).
    pub fn new(config: Config) -> Result<Self, ConfigError> {
        Self::with_recycling(config, RecyclingMethod::Fast)
    }

    /// Test and operator override for the pool recycling method.
    ///
    /// Production callers should use [`Self::new`]. Negative-control fixtures may select
    /// `RecyclingMethod::Fast` with `connection_recovery` disabled so a fault fires on the
    /// handler's first statement rather than during pool recycling.
    pub fn with_recycling(
        config: Config,
        recycling_method: RecyclingMethod,
    ) -> Result<Self, ConfigError> {
        Self::build(config, recycling_method, outbound::default_transport())
    }

    /// Construct with an explicit outbound transport. Production callers use [`Self::new`]; tests install a recording fake (#5339).
    pub fn with_outbound(
        config: Config,
        outbound: Arc<dyn outbound::OutboundHttp>,
    ) -> Result<Self, ConfigError> {
        Self::build(config, RecyclingMethod::Fast, outbound)
    }

    /// Construct with an explicit pool recycling method and outbound
    /// transport; test-only combination.
    pub fn with_recycling_and_outbound(
        config: Config,
        recycling_method: RecyclingMethod,
        outbound: Arc<dyn outbound::OutboundHttp>,
    ) -> Result<Self, ConfigError> {
        Self::build(config, recycling_method, outbound)
    }

    fn build(
        config: Config,
        recycling_method: RecyclingMethod,
        outbound: Arc<dyn outbound::OutboundHttp>,
    ) -> Result<Self, ConfigError> {
        let tls = native_tls::TlsConnector::new().map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            ConfigError("TLS initialization failed")
        })?;
        let manager = Manager::from_config(
            config.database,
            MakeTlsConnector::new(tls),
            ManagerConfig { recycling_method },
        );
        let pool = Pool::builder(manager)
            .max_size(config.pool_size)
            .runtime(Runtime::Tokio1)
            .timeouts(Timeouts {
                wait: Some(config.pool_timeout),
                create: Some(config.pool_timeout),
                recycle: Some(config.pool_timeout),
            })
            .build()
            .map_err(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                ConfigError("pool configuration failed")
            })?;
        Ok(Self {
            pool,
            jwt_secret: config.jwt_secret,
            preview_token_secret: config.preview_token_secret,
            request_timeout: config.request_timeout,
            access_token_expire_minutes: config.access_token_expire_minutes,
            refresh_token_expire_days: config.refresh_token_expire_days,
            environment: config.environment,
            connection_recovery: true,
            outbound,
            comicvine_limits: comicvine_limits::ComicVineLimits::default(),
        })
    }

    /// The recording fake outbound client when one is installed (test
    /// contexts), so tests can assert on recorded calls.
    pub fn recording_fake(&self) -> Option<&outbound::RecordingFakeOutbound> {
        self.outbound.as_any().downcast_ref()
    }
}

/// Serve until shutdown, drain active requests, and bound even stalled connections.
pub async fn serve(
    listener: tokio::net::TcpListener,
    app: Router,
    state: Arc<AppState>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), &'static str> {
    let drain_timeout = state.request_timeout + Duration::from_secs(1);
    let (shutdown_send, mut shutdown_receive) = tokio::sync::watch::channel(false);
    let signal_task = tokio::spawn(async move {
        shutdown.await;
        let _ = shutdown_send.send(true);
    });
    let mut graceful_receive = shutdown_receive.clone();
    let server = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = graceful_receive.changed().await;
        })
        .into_future();
    tokio::pin!(server);
    let result = tokio::select! {
        result = &mut server => result.map_err(|e| { tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            ); "HTTP server failed" }),
        _ = shutdown_receive.changed() => {
            match tokio::time::timeout(drain_timeout, &mut server).await {
                Ok(result) => result.map_err(|e| { tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            ); "HTTP server failed" }),
                Err(_) => Err("shutdown drain deadline exceeded"),
            }
        }
    };
    signal_task.abort();
    state.pool.close();
    result
}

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
    /// 503 with `Retry-After: 30` and the `database_unavailable` envelope.
    DatabaseUnavailable,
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
    /// `Retry-After` header survives message rewording.
    pub fn database_unavailable() -> Self {
        Self::DatabaseUnavailable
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
            ApiError::DatabaseUnavailable => StatusCode::SERVICE_UNAVAILABLE,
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
            ApiError::DatabaseUnavailable => "Database temporarily unavailable",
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
        matches!(self, ApiError::DatabaseUnavailable)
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

#[derive(Serialize)]
struct ErrorBody<'a> {
    detail: &'a str,
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.is_database_unavailable() {
            return (
                self.status(),
                [("Retry-After", "30")],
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

tokio::task_local! {
    /// Absolute wall-clock deadline of the in-flight HTTP request (#6039).
    ///
    /// Installed once by [`bound_request`] and read by the shared database
    /// helpers through [`request_deadline`]. Every database phase of a request —
    /// auth checkout, recovery retries, probes, statements and transactions —
    /// derives its timeout from this single monotonic budget instead of resetting
    /// a full `request_timeout` at each layer. Task-locals are request-scoped, so
    /// concurrent requests never share a budget. Outside a request task (startup,
    /// tooling, direct unit tests) no deadline is installed and callers keep the
    /// configured cap.
    pub(crate) static REQUEST_DEADLINE: Instant;
}

/// Deadline of the current request, when this future runs inside the request
/// task installed by [`bound_request`]. Never panics when absent.
pub(crate) fn request_deadline() -> Option<Instant> {
    REQUEST_DEADLINE.try_with(|deadline| *deadline).ok()
}

async fn bound_request(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let method = request.method().clone();
    let started = Instant::now();
    // Cron drains are explicitly awaited, and bounded by the Vercel invocation.
    let mut timeout = request_timeout_for(request.uri().path(), state.request_timeout);
    // Related comic discovery is materially more expensive than the ordinary
    // intelligence read. The frontend allows 60 s (COMICVINE_RELATED_TIMEOUT_MS)
    // so the server must too, otherwise a genuine slow query becomes a 503
    // before the client can receive the response (#6194, #6332).
    let path = request.uri().path();
    let query = request.uri().query();
    eprintln!("DEBUG: path={:?}, query={:?}", path, query);
    if path.starts_with("/api/v2/issues/")
        && path.ends_with("/comicvine")
        && query.is_some_and(|q| q.contains("include_related=true"))
    {
        timeout = Duration::from_secs(60);
    }
    // One deadline for the whole request. Database phases read it through
    // `request_deadline()` and cap their own waits to the time actually left,
    // so recovery retries cannot consume a fresh budget at every layer (#6039).
    // A clock overflow leaves no extra budget rather than granting more time.
    let deadline = match started.checked_add(timeout) {
        Some(deadline) => deadline,
        None => started,
    };
    let response =
        tokio::time::timeout(timeout, REQUEST_DEADLINE.scope(deadline, next.run(request)))
            .await
            .unwrap_or_else(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                ApiError::RequestTimeout.into_response()
            });
    // No URI, query, headers, credentials, SQL or upstream error strings in request logs.
    tracing::info!(method = %method, status = response.status().as_u16(), elapsed_ms = started.elapsed().as_millis() as u64, "request completed");
    response
}

/// Replace Rust's default panic hook in production with a payload-free signal.
///
/// `catch_unwind` invokes the hook *before* returning an error. Without this,
/// a handler panic can return sanitized JSON yet still leak its message, source
/// location, or user content through Vercel's stderr logs. This is process-wide
/// by design and is installed once at the native Rust executable entrypoints.
pub fn install_sanitized_panic_hook() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        std::panic::set_hook(Box::new(|_| {
            eprintln!("native Rust panic: payload and location redacted");
        }));
    });
}

/// Map a handler panic to the standard 500 JSON body without leaking details.
///
/// The panic payload and location are deliberately never logged: payloads can
/// carry user data or secrets. Only a fixed message is emitted so the failure
/// stays attributable without exposing request content (#4742).
async fn catch_panic(request: Request, next: Next) -> Response {
    let future = next.run(request);
    let mut future = Box::pin(future);
    std::future::poll_fn(|context| {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            future.as_mut().poll(context)
        })) {
            Ok(poll) => poll,
            Err(_) => {
                tracing::error!("request handler panicked");
                std::task::Poll::Ready(
                    ApiError::with_status(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "Internal Server Error".to_string(),
                    )
                    .into_response(),
                )
            }
        }
    })
    .await
}

/// Emit truthful runtime identity on every response from this native process.
///
/// This is the shared response boundary for both the standalone service and the
/// Vercel ingress. The value is `rust` because this process is the Rust
/// implementation; it is never derived from the API version or request path.
/// Inserting at the outermost layer covers handler responses as well as
/// authentication/CSRF rejections, timeouts, panics and 404/405 fallbacks
/// (#5121).
async fn runtime_identity(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    let value = axum::http::HeaderValue::from_static("rust");
    headers.insert("x-comicpile-api-runtime", value);
    response
}

/// Mount health and bootstrap routes; no partial-success fallback.
pub fn router(state: Arc<AppState>) -> Router {
    use auth::middleware::csrf_middleware;
    routes::mount_all(Router::new())
        .fallback(|| async { ApiError::NotFound("Not Found".to_string()) })
        .method_not_allowed_fallback(|| async {
            ApiError::MethodNotAllowed("Method Not Allowed".to_string())
        })
        .layer(middleware::from_fn_with_state(state.clone(), bound_request))
        .layer(axum::middleware::from_fn(csrf_middleware))
        .layer(axum::middleware::from_fn(catch_panic))
        .layer(axum::middleware::from_fn(http_cache::apply))
        .layer(axum::middleware::from_fn(runtime_identity))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use tower::ServiceExt;

    #[test]
    fn release_sync_ingress_deadline_exceeds_handler_budget() {
        let default = Duration::from_secs(3);
        let bound = request_timeout_for("/api/v2/cron/release-sync", default);
        assert!(
            bound > reading_plan_sync::CRON_MAX_DURATION,
            "the release-sync ingress deadline must be reachable after the handler budget"
        );
        assert_eq!(
            bound,
            reading_plan_sync::CRON_MAX_DURATION + Duration::from_secs(10)
        );
        for roster_read in [
            "/api/v2/comicvine/series/42/issues",
            "/api/v2/comicvine/resolve",
        ] {
            assert_eq!(
                request_timeout_for(roster_read, default),
                comicvine_v2::ROSTER_REQUEST_DEADLINE,
                "{roster_read}"
            );
        }
        assert_eq!(
            request_timeout_for("/api/v2/comicvine/search/series", default),
            default
        );
        assert_eq!(
            request_timeout_for("/api/v2/comicvine/series:import", default),
            Duration::from_secs(120)
        );
        assert_eq!(
            request_timeout_for("/api/v2/comicvine/series/42/import-status", default),
            default
        );
        assert_eq!(
            request_timeout_for("/api/v1/roll/bootstrap", default),
            default
        );
    }

    #[tokio::test]
    async fn timeout_cancels_work_and_returns_json() {
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("10".into()),
            _ => None,
        })
        .unwrap();
        let state = Arc::new(AppState::new(config).unwrap());
        let app = Router::new()
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    "unexpected success"
                }),
            )
            .layer(middleware::from_fn_with_state(state, bound_request));
        let response = app
            .oneshot(Request::builder().uri("/slow").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            to_bytes(response.into_body(), 4096).await.unwrap(),
            r#"{"detail":"Request timed out"}"#
        );
    }

    #[tokio::test]
    async fn retired_v1_membership_routes_return_404_in_inner_router() {
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let state = Arc::new(AppState::new(config).unwrap());
        for (method, uri) in [
            ("POST", "/api/v1/threads/groups:batch"),
            ("GET", "/api/v1/reading-order-groups/threads/42/groups"),
            ("GET", "/api/v1/reading-order-groups/7/plans"),
            ("POST", "/api/v1/reading-order-groups/7/members"),
            ("POST", "/api/v1/reading-order-groups/7/issue-ranges"),
            ("DELETE", "/api/v1/reading-order-groups/7/members/10"),
        ] {
            let response = router(Arc::clone(&state))
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(uri)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {uri}");
            let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
            assert_eq!(
                String::from_utf8_lossy(&bytes),
                r#"{"detail":"Not Found"}"#,
                "{method} {uri}"
            );
        }
    }

    #[tokio::test]
    async fn retired_unowned_legacy_routes_return_404_in_inner_router() {
        // #5958: inner-router parity with the Vercel ingress negative probes.
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let state = Arc::new(AppState::new(config).unwrap());
        let retired: &[(&str, &str)] = &[
            ("GET", "/api/v1/creators"),
            ("GET", "/api/v1/creators/"),
            ("GET", "/api/v1/creators/summaries"),
            ("PUT", "/api/v1/releases/"),
            ("GET", "/api/v1/releases/source"),
            ("GET", "/api/v1/releases/7"),
            ("POST", "/api/v1/releases/7/retract"),
            ("GET", "/api/v1/continuity-rules/"),
            ("POST", "/api/v1/continuity-rules/"),
            ("GET", "/api/v1/continuity-rules/3"),
            ("PUT", "/api/v1/continuity-rules/3"),
            ("DELETE", "/api/v1/continuity-rules/3"),
            ("GET", "/api/v1/issues/7/comicvine"),
            ("GET", "/api/v1/comicvine/series/42/import-status"),
            ("GET", "/api/v1/roll/events/9/recommendation-explanation"),
            ("GET", "/api/roll/events/9/recommendation-explanation"),
            ("GET", "/api/v1/cron/release-sync"),
            ("POST", "/api/v1/threads/"),
            ("POST", "/api/v1/threads/check-duplicates"),
            ("PUT", "/api/v1/threads/21"),
            ("DELETE", "/api/v1/threads/21"),
            ("GET", "/api/v1/threads/21/issues"),
            ("POST", "/api/v1/threads/21/issues"),
            ("GET", "/api/v1/threads/21/issues/creators"),
            ("POST", "/api/v1/threads/21/issues:reorder"),
            ("GET", "/api/v1/threads/21/issues:validateOrder"),
            ("GET", "/api/v1/threads/21/reading-orders"),
            ("PUT", "/api/v1/threads/21/test-backdate"),
            ("PUT", "/api/v1/reading-order-groups/7/order"),
            ("POST", "/api/v1/catalog/series-mappings/preview"),
            (
                "POST",
                "/api/v1/continuity-plans/7/reading-orders/project-preview",
            ),
        ];
        for (method, uri) in retired {
            let response = router(Arc::clone(&state))
                .oneshot(
                    Request::builder()
                        .method(*method)
                        .uri(*uri)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {uri}");
            let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
            assert_eq!(
                String::from_utf8_lossy(&bytes),
                r#"{"detail":"Not Found"}"#,
                "{method} {uri}"
            );
        }
    }

    #[tokio::test]
    async fn v2_group_crud_is_mounted_and_retired_v1_crud_returns_404_in_inner_router() {
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let state = Arc::new(AppState::new(config).unwrap());
        for (method, uri) in [
            ("GET", "/api/v2/readingOrderGroups"),
            ("POST", "/api/v2/readingOrderGroups"),
            ("GET", "/api/v2/readingOrderGroups/7"),
            ("PATCH", "/api/v2/readingOrderGroups/7"),
            ("DELETE", "/api/v2/readingOrderGroups/7"),
        ] {
            let response = router(Arc::clone(&state))
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(uri)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_ne!(response.status(), StatusCode::NOT_FOUND, "{method} {uri}");
        }
        for (method, uri) in [
            ("GET", "/api/v1/reading-order-groups/"),
            ("POST", "/api/v1/reading-order-groups/"),
            ("GET", "/api/v1/reading-order-groups/7"),
            ("PATCH", "/api/v1/reading-order-groups/7"),
            ("DELETE", "/api/v1/reading-order-groups/7"),
            ("GET", "/api/v1/reading-order-groups/7/detail"),
            ("GET", "/api/v2/readingOrderGroups/7/detail"),
        ] {
            let response = router(Arc::clone(&state))
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(uri)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {uri}");
            let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
            assert_eq!(
                String::from_utf8_lossy(&bytes),
                r#"{"detail":"Not Found"}"#,
                "{method} {uri}"
            );
        }
    }

    #[test]
    fn api_error_variants_carry_typed_status_and_detail() {
        let cases = [
            (
                ApiError::DatabaseUnavailable,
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
        assert!(ApiError::DatabaseUnavailable.is_database_unavailable());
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
        let response = ApiError::DatabaseUnavailable.into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let retry_after = response
            .headers()
            .get("Retry-After")
            .and_then(|value| value.to_str().ok());
        assert_eq!(retry_after, Some("30"));
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let text = std::str::from_utf8(&body).unwrap();
        assert!(text.contains("\"code\":\"database_unavailable\""));
        assert!(text.contains("Database temporarily unavailable. Please retry."));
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

    /// #6039: the request middleware installs the single deadline that every
    /// database phase reads. Handler tasks must see it; unrelated tasks must not.
    #[tokio::test]
    async fn bound_request_installs_the_shared_database_deadline() {
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some("postgres://reader@localhost/comic_pile".to_string()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic".to_string()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("250".to_string()),
            _ => None,
        })
        .unwrap();
        let state = Arc::new(AppState::new(config).unwrap());

        async fn probe(State(state): State<Arc<AppState>>) -> Response {
            let budget = db::db_budget(&state);
            Json(serde_json::json!({
                "installed": request_deadline().is_some(),
                "budget_ms": budget.as_millis(),
            }))
            .into_response()
        }

        let app = Router::new()
            .route("/probe", get(probe))
            .layer(middleware::from_fn_with_state(state.clone(), bound_request))
            .with_state(state);
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/probe")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["installed"], serde_json::json!(true));
        assert!(value["budget_ms"].as_u64().unwrap_or(u64::MAX) <= 250);
        // Task-local scope ends with the request; other work keeps no deadline.
        assert!(request_deadline().is_none());
    }

    /// Related comic discovery (`include_related=true`) gets a 60 s deadline
    /// instead of the default request timeout so a slow but legitimate query
    /// does not become a 503 (#6194, #6332).
    #[tokio::test]
    async fn bound_request_gives_related_discovery_a_60s_deadline() {
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some("postgres://reader@localhost/comic_pile".to_string()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic".to_string()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("5000".to_string()),
            _ => None,
        })
        .unwrap();
        let state = Arc::new(AppState::new(config).unwrap());

        async fn probe(State(state): State<Arc<AppState>>) -> Response {
            let deadline = request_deadline();
            let now = Instant::now();
            let remaining_ms = deadline.map(|d| d.saturating_duration_since(now).as_millis()).unwrap_or(0);
            Json(serde_json::json!({
                "installed": deadline.is_some(),
                "deadline_remaining_ms": remaining_ms,
            }))
            .into_response()
        }

        let app = Router::new()
            .route("/api/v2/issues/1/comicvine", get(probe))
            .route("/api/v2/issues/2/comicvine", get(probe))
            .layer(middleware::from_fn_with_state(state.clone(), bound_request))
            .with_state(state);

        // Ordinary issue intelligence read uses the default timeout.
        let response = app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v2/issues/1/comicvine")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["installed"], serde_json::json!(true));
        // Default 5000 ms timeout should be the deadline.
        assert!(value["deadline_remaining_ms"].as_u64().unwrap_or(u64::MAX) <= 5000);
        assert!(value["deadline_remaining_ms"].as_u64().unwrap_or(0) > 0);

        // Related discovery with include_related=true gets 60 s.
        let response = app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v2/issues/2/comicvine?include_related=true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["installed"], serde_json::json!(true));
        // Debug: print the actual deadline remaining
        eprintln!("deadline_remaining_ms = {:?}", value["deadline_remaining_ms"]);
        // 60 s = 60000 ms, with some margin for clock resolution.
        assert!(value["deadline_remaining_ms"].as_u64().unwrap_or(0) >= 55000);
        assert!(value["deadline_remaining_ms"].as_u64().unwrap_or(u64::MAX) <= 60000);
    }

    #[tokio::test]
    async fn panic_maps_to_standard_500_json_without_leaking_payload() {
        async fn panicking() -> Response {
            panic!("secret canary in panic payload");
        }
        let app = Router::new()
            .route("/panic", get(panicking))
            .route(
                "/ok",
                get(|| async { Json(serde_json::json!({"ok": true})) }),
            )
            .layer(middleware::from_fn(catch_panic));
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/panic")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        assert_eq!(body, r#"{"detail":"Internal Server Error"}"#);
        assert!(
            !String::from_utf8_lossy(&body).contains("canary"),
            "panic payload must never reach the response body"
        );
        let response = app
            .oneshot(Request::builder().uri("/ok").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn production_router_keeps_normal_statuses_unchanged() {
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let app = router(Arc::new(AppState::new(config).unwrap()));
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/no-such-route")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            to_bytes(response.into_body(), 4096).await.unwrap(),
            r#"{"detail":"Not Found"}"#
        );
    }

    /// Build the real production router without touching a database. None of
    /// these probes needs a live connection: success, auth rejection and the
    /// fallback are all resolved before any handler checks out a socket.
    fn standalone_app() -> Router {
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        router(Arc::new(AppState::new(config).unwrap()))
    }

    #[tokio::test]
    async fn standalone_router_emits_rust_runtime_identity_on_success() {
        let response = standalone_app()
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
    }

    #[tokio::test]
    async fn standalone_router_emits_rust_runtime_identity_on_not_found() {
        let response = standalone_app()
            .oneshot(
                Request::builder()
                    .uri("/no-such-route")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
    }

    #[tokio::test]
    async fn standalone_router_emits_rust_runtime_identity_on_auth_rejection() {
        // No Authorization header: the AuthenticatedUser extractor rejects the
        // request with 401 before any database lookup.
        let response = standalone_app()
            .oneshot(
                Request::builder()
                    .uri("/api/v2/auth/me")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
    }

    #[tokio::test]
    async fn runtime_identity_covers_rejections_from_inner_layers() {
        // A rejection produced by an inner middleware must still carry the
        // identity because the header is inserted at the outermost boundary.
        async fn reject() -> Response {
            ApiError::Forbidden("denied".to_string()).into_response()
        }
        let app = Router::new()
            .route("/protected", get(reject))
            .layer(axum::middleware::from_fn(runtime_identity));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/protected")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
    }

    #[test]
    fn panic_hook_child_never_logs_sensitive_payload() {
        if std::env::var_os("COMICPILE_PANIC_HOOK_CHILD").is_none() {
            return;
        }
        install_sanitized_panic_hook();
        panic!("secret-canary-panic-message");
    }

    #[test]
    fn panic_hook_redacts_payload_in_real_subprocess() {
        // Never replace the hook of this shared test process: the child is
        // isolated so parallel Rust tests retain their normal failure output.
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::panic_hook_child_never_logs_sensitive_payload",
                "--nocapture",
            ])
            .env("COMICPILE_PANIC_HOOK_CHILD", "1")
            .output()
            .unwrap();
        assert!(!output.status.success(), "child must panic and fail");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stderr.contains("native Rust panic: payload and location redacted"));
        assert!(
            !stderr.contains("secret-canary-panic-message")
                && !stdout.contains("secret-canary-panic-message"),
            "panic payload must not escape to stdout/stderr"
        );
    }

    #[test]
    fn lints_forbid_unwrap_in_production_code() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let manifest = std::fs::read_to_string(&path).expect("read service manifest");
        assert!(
            manifest.contains("unwrap_used") && manifest.contains("expect_used"),
            "manifest must deny unwrap/expect so a new production panic fails CI (see #4742)"
        );
    }
}
