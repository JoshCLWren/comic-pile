//! Native Roll service with authenticated, owner-scoped PostgreSQL access.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

// Top-level module declarations are derived by `build.rs`, which scans
// `src/` (see `build_module_scan.rs`): adding a module file under `src/`
// registers it with no edit here. The callback macro is defined and
// invoked in this file, so each module resolves against `src/` -- never
// against a shared `OUT_DIR` copied from another worktree (the same
// reason `routes/mod.rs` expands its generated registration in place).
include!(concat!(env!("OUT_DIR"), "/modules_generated.rs"));

macro_rules! declare_top_level_module {
    ($vis:vis, $name:ident) => {
        $vis mod $name;
    };
}

for_each_top_level_module!(declare_top_level_module);

pub(crate) use api_error::ErrorBody;
pub use api_error::{error_kind, ApiError};

#[cfg(test)]
mod roll_contract_tests;

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use config::{Config, ConfigError, JwtSecret};
use deadpool_postgres::{Hook, Manager, ManagerConfig, Pool, RecyclingMethod, Runtime, Timeouts};
use postgres_native_tls::MakeTlsConnector;
use request_timeout::request_timeout_for_uri;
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
    /// Deployment environment; used for environment-aware error sanitization (e.g. validation details are omitted in production).
    pub environment: config::Environment,
    /// Validate a checked-out socket with a read-only probe before a handler can use it, replacing one that cannot carry a statement (#4732).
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

    /// Construct with an explicit pool recycling method and outbound transport; test-only combination.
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
        request_cancel::install_tls(MakeTlsConnector::new(tls.clone()));
        let manager = Manager::from_config(
            config.database,
            MakeTlsConnector::new(tls),
            ManagerConfig { recycling_method },
        );
        let pool = Pool::builder(manager)
            .pre_recycle(Hook::sync_fn(request_cancel::pre_recycle))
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
    let app = app.layer(middleware::from_fn(ingress::log_completion));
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

tokio::task_local! {
    /// Request ID of the in-flight HTTP request, attributed to every database
    /// phase log (checkout/probe, lock, snapshot, SQL, commit) so a slow
    /// request's 10s can be traced to the exact request that spent it (#7944).
    ///
    /// Installed once by [`bound_request`] from the `x-vercel-id` header (or a
    /// generated UUID). Task-locals are request-scoped, so concurrent requests
    /// never share an ID.
    pub(crate) static REQUEST_ID: Option<String>;
}

/// Deadline of the current request, when this future runs inside the request
/// task installed by [`bound_request`]. Never panics when absent.
pub(crate) fn request_deadline() -> Option<Instant> {
    REQUEST_DEADLINE.try_with(|deadline| *deadline).ok()
}

/// Request ID of the current request, when installed by [`bound_request`].
/// Never panics when absent; callers fall back to `"unbound"`.
pub(crate) fn request_id() -> String {
    REQUEST_ID
        .try_with(|id| id.clone())
        .unwrap_or_else(|_| "unbound".to_string())
}

async fn bound_request(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let started = Instant::now();
    // Cron drains are explicitly awaited, and bounded by the Vercel invocation.
    let timeout = request_timeout_for_uri(request.uri(), state.request_timeout);
    // One deadline for the whole request. Database phases read it through
    // `request_deadline()` and cap their own waits to the time actually left,
    // so recovery retries cannot consume a fresh budget at every layer (#6039).
    // A clock overflow leaves no extra budget rather than granting more time.
    let deadline = match started.checked_add(timeout) {
        Some(deadline) => deadline,
        None => started,
    };
    // The request ID attributes every database phase (checkout/probe, lock,
    // snapshot, SQL, commit) to the exact request that spent the 10s (#7944).
    // Reuse the ingress request ID when present; otherwise mint one so logs are
    // still attributable.
    let request_id = request
        .headers()
        .get("x-vercel-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
    let route = request.uri().path().to_owned();
    // Dropping the request (client gone, or deadline reached) cancels the
    // PostgreSQL statements it still runs (#7621).
    let handler = request_cancel::Cancellable::new(
        route.clone(),
        REQUEST_DEADLINE.scope(
            deadline,
            REQUEST_ID.scope(Some(request_id.clone()), next.run(request)),
        ),
    );
    tokio::time::timeout(timeout, handler)
        .await
        .unwrap_or_else(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            tracing::warn!(
                %request_id,
                route,
                elapsed_ms = started.elapsed().as_millis() as u64,
                timeout_ms = timeout.as_millis() as u64,
                "request deadline exceeded"
            );
            ApiError::RequestTimeout.into_response()
        })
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

/// Mount every native route family; no partial-success fallback.
pub fn router(state: Arc<AppState>) -> Router {
    use auth::middleware::csrf_middleware;
    routes::mount_all(Router::new())
        .fallback(|| async { ApiError::NotFound("Not Found".to_string()) })
        .method_not_allowed_fallback(|| async {
            ApiError::MethodNotAllowed("Method Not Allowed".to_string())
        })
        .layer(middleware::from_fn_with_state(
            state.clone(),
            http_cache::library_revalidation,
        ))
        .layer(middleware::from_fn_with_state(state.clone(), bound_request))
        .layer(axum::middleware::from_fn(csrf_middleware))
        .layer(axum::middleware::from_fn(catch_panic))
        .layer(axum::middleware::from_fn(http_cache::apply))
        .layer(axum::middleware::from_fn(runtime_identity))
        .with_state(state)
}
