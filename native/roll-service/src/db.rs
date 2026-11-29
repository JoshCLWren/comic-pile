//! Bounded database reads. All reading-domain lookups require verified ownership.
use crate::{auth::AuthenticatedUser, ApiError, AppState};
use axum::http::StatusCode;
use deadpool_postgres::Object;
use std::time::{Duration, Instant};
use tokio_postgres::{types::ToSql, Row};

tokio::task_local! {
    /// Per-request monotonic deadline shared across all database phases.
    ///
    /// `bound_request` installs this so checkout, probe, and query timeouts do
    /// not reset the budget at each layer. When absent (direct test calls), db
    /// helpers fall back to `state.request_timeout`.
    static REQUEST_DEADLINE: Instant;
}

/// Run `future` with a shared database deadline for the current request.
pub async fn scope_request_deadline<F>(deadline: Instant, future: F) -> F::Output
where
    F: std::future::Future,
{
    REQUEST_DEADLINE.scope(deadline, future).await
}

/// Physical connections one checkout may try before reporting unavailability.
///
/// A single idle socket is the production failure (#4732); a few attempts also
/// cover a small pool whose sockets all died in the same freeze. The bound keeps
/// recovery from turning into an unbounded connect loop.
const CHECKOUT_ATTEMPTS: usize = 3;

/// A live database answers `SELECT 1` in milliseconds; a half-open socket hangs.
///
/// The probe is capped so a bounded recovery still fits inside the request
/// deadline instead of letting the outer middleware turn it into a generic
/// request timeout.
const MAX_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Small bounded backoff between transient acquisition/probe failures.
/// Keeps retry storms from hammering a recovering dependency while staying
/// within a request budget.
const RETRY_BACKOFF_BASE_MS: u64 = 25;
const RETRY_BACKOFF_MAX_MS: u64 = 100;

fn request_deadline(state: &AppState) -> Instant {
    REQUEST_DEADLINE
        .try_with(|d| *d)
        .unwrap_or_else(|_| Instant::now() + state.request_timeout)
}

pub(crate) fn remaining_budget(deadline: Instant) -> Option<Duration> {
    let now = Instant::now();
    (deadline > now).then(|| deadline - now)
}

/// Remaining request-scoped database budget, falling back to state timeout.
pub(crate) fn remaining_request_timeout(state: &AppState) -> Duration {
    let deadline = request_deadline(state);
    remaining_budget(deadline).unwrap_or(Duration::from_millis(0))
}

fn retry_backoff(attempt: usize) -> Duration {
    let shift = attempt.saturating_sub(1).min(4) as u32;
    let ms = (RETRY_BACKOFF_BASE_MS.saturating_mul(1_u64 << shift)).min(RETRY_BACKOFF_MAX_MS);
    // Small deterministic jitter avoids synchronized retry storms.
    let jitter = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_millis() as u64
        % 20;
    Duration::from_millis(ms.saturating_add(jitter))
}

fn classify_acquire_error(error: &deadpool_postgres::PoolError) -> &'static str {
    match error {
        deadpool_postgres::PoolError::Timeout(_) => "acquire_timeout",
        deadpool_postgres::PoolError::Backend(_) => "acquire_backend",
        deadpool_postgres::PoolError::Closed => "acquire_closed",
        _ => "acquire_error",
    }
}

fn is_permanent_acquire_backend(error: &tokio_postgres::Error) -> bool {
    let Some(db_error) = error.as_db_error() else {
        return false;
    };
    let code = db_error.code().code();
    code.starts_with("28") // invalid auth
        || code.starts_with("3D") // invalid catalog
        || code.starts_with("3F") // invalid schema
        || code.starts_with("42") // syntax/access rule
        || code.starts_with("22") // data exception
        || code.starts_with("23") // integrity constraint
}

fn is_transient_acquire_error(error: &deadpool_postgres::PoolError) -> bool {
    match error {
        deadpool_postgres::PoolError::Timeout(_) => true,
        deadpool_postgres::PoolError::Backend(backend) => !is_permanent_acquire_backend(backend),
        deadpool_postgres::PoolError::Closed => false,
        _ => false,
    }
}

/// A backend rejection no retry can fix: bad credentials, a missing database,
/// an invalid catalog/schema, or an access/syntax defect.
fn is_permanent_acquire_error(error: &deadpool_postgres::PoolError) -> bool {
    matches!(
        error,
        deadpool_postgres::PoolError::Backend(backend) if is_permanent_acquire_backend(backend)
    )
}

/// Map an exhausted pool acquisition into the public status contract.
///
/// A permanent backend rejection cannot recover by retrying and is not
/// reader-actionable availability, so it keeps the internal-error contract
/// [`query_error_for`] already uses. Exhausted transient failures and a closed
/// pool stay retryable `503 database_unavailable`.
fn acquire_failure(error: &deadpool_postgres::PoolError) -> ApiError {
    if is_permanent_acquire_error(error) {
        tracing::error!(
            operation = "database.checkout",
            stage = "acquire",
            class = "acquire_permanent",
            "permanent database acquire failure"
        );
        return ApiError::Internal("Internal Server Error".to_string());
    }
    ApiError::database_unavailable()
}

fn log_exhausted_recovery(
    stage: &'static str,
    class: &'static str,
    attempt: usize,
    started: Instant,
    deadline: Instant,
) {
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let remaining_ms = remaining_budget(deadline)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    tracing::warn!(
        operation = "database.checkout",
        stage,
        class,
        attempt,
        max_attempts = CHECKOUT_ATTEMPTS,
        elapsed_ms,
        remaining_ms,
        "database recovery exhausted"
    );
}

/// Pool wait/create deadlines are configured at startup; no unbounded retry loop.
///
/// Every checkout first proves the physical socket can carry a statement. A
/// pooled connection can be half-open after an idle freeze or platform pause:
/// `is_closed` is false and the driver only learns otherwise when the first
/// statement hangs or the peer resets. Validating here means every mounted
/// handler, authentication included, starts on a live connection before it can
/// write anything. The probe is the request's first statement, so recovery never
/// replays handler SQL, a write, or an audit event.
///
/// A connection that cannot carry the probe is discarded rather than returned to
/// the pool. Ordinary SQL errors never reach this path: the probe cannot produce
/// one, and handler statements keep their existing classification in
/// [`query_error_for`].
pub async fn checkout(state: &AppState) -> Result<Object, ApiError> {
    let deadline = request_deadline(state);
    let started = Instant::now();
    if !state.connection_recovery {
        return acquire_once(state, deadline, started, 1).await;
    }
    recover(state, deadline, started).await
}

/// Replace pooled sockets that cannot carry a statement, bounded to
/// [`CHECKOUT_ATTEMPTS`]. Transient acquisition failures are also recovered
/// before any handler statement can run.
async fn recover(
    state: &AppState,
    deadline: Instant,
    started: Instant,
) -> Result<Object, ApiError> {
    let mut attempt = 1;
    loop {
        let remaining = remaining_budget(deadline).ok_or_else(|| {
            log_exhausted_recovery(
                "acquire",
                "request_budget_exhausted",
                attempt,
                started,
                deadline,
            );
            ApiError::database_unavailable()
        })?;
        match tokio::time::timeout(remaining, state.pool.get()).await {
            Ok(Ok(connection)) => match probe(state, connection, deadline).await {
                Ok(connection) => return Ok(connection),
                Err(error) if error.is_database_unavailable() && attempt < CHECKOUT_ATTEMPTS => {
                    tracing::warn!(
                        operation = "database.checkout",
                        stage = "probe",
                        class = "probe_unavailable",
                        attempt,
                        max_attempts = CHECKOUT_ATTEMPTS,
                        elapsed_ms = started.elapsed().as_millis() as u64,
                        remaining_ms = remaining_budget(deadline)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0),
                        "discarding a pooled connection that could not carry its first statement"
                    );
                    attempt += 1;
                    maybe_backoff(attempt - 1, deadline).await?;
                }
                Err(error) => {
                    if error.is_database_unavailable() {
                        log_exhausted_recovery(
                            "probe",
                            "probe_unavailable",
                            attempt,
                            started,
                            deadline,
                        );
                    }
                    return Err(error);
                }
            },
            Ok(Err(error)) => {
                let class = classify_acquire_error(&error);
                tracing::debug!(
                    operation = "database.checkout",
                    stage = "acquire",
                    class,
                    error_kind = crate::error_kind(&error),
                    attempt,
                    "database acquire failed"
                );
                if !is_transient_acquire_error(&error) || attempt >= CHECKOUT_ATTEMPTS {
                    log_exhausted_recovery("acquire", class, attempt, started, deadline);
                    return Err(acquire_failure(&error));
                }
                tracing::warn!(
                    operation = "database.checkout",
                    stage = "acquire",
                    class,
                    attempt,
                    max_attempts = CHECKOUT_ATTEMPTS,
                    elapsed_ms = started.elapsed().as_millis() as u64,
                    remaining_ms = remaining_budget(deadline)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0),
                    "transient database acquire failure; retrying before handler execution"
                );
                attempt += 1;
                maybe_backoff(attempt - 1, deadline).await?;
            }
            Err(_) => {
                log_exhausted_recovery("acquire", "acquire_timeout", attempt, started, deadline);
                return Err(ApiError::database_unavailable());
            }
        }
    }
}

async fn maybe_backoff(failed_attempt: usize, deadline: Instant) -> Result<(), ApiError> {
    let Some(remaining) = remaining_budget(deadline) else {
        return Err(ApiError::database_unavailable());
    };
    let backoff = retry_backoff(failed_attempt).min(remaining);
    if !backoff.is_zero() {
        tokio::time::sleep(backoff).await;
    }
    Ok(())
}

/// Bounded pool acquisition when recovery is disabled.
async fn acquire_once(
    state: &AppState,
    deadline: Instant,
    started: Instant,
    attempt: usize,
) -> Result<Object, ApiError> {
    let remaining = remaining_budget(deadline).ok_or_else(|| {
        log_exhausted_recovery(
            "acquire",
            "request_budget_exhausted",
            attempt,
            started,
            deadline,
        );
        ApiError::database_unavailable()
    })?;
    match tokio::time::timeout(remaining, state.pool.get()).await {
        Ok(Ok(connection)) => Ok(connection),
        Ok(Err(error)) => {
            let class = classify_acquire_error(&error);
            tracing::debug!(
                operation = "database.checkout",
                stage = "acquire",
                class,
                error_kind = crate::error_kind(&error),
                attempt,
                "database acquire failed"
            );
            log_exhausted_recovery("acquire", class, attempt, started, deadline);
            Err(acquire_failure(&error))
        }
        Err(_) => {
            log_exhausted_recovery("acquire", "acquire_timeout", attempt, started, deadline);
            Err(ApiError::database_unavailable())
        }
    }
}

/// Prove a checked-out connection can carry a statement.
///
/// Dropping the probe future (timeout or outer request cancellation) discards
/// the physical connection, because PostgreSQL may still be executing work on
/// it. A failed or cancelled probe is never returned to the pool.
async fn probe(
    state: &AppState,
    connection: Object,
    deadline: Instant,
) -> Result<Object, ApiError> {
    struct Pending(Option<Object>);
    impl Drop for Pending {
        fn drop(&mut self) {
            if let Some(connection) = self.0.take() {
                drop(Object::take(connection));
            }
        }
    }
    let Some(remaining) = remaining_budget(deadline) else {
        drop(Object::take(connection));
        return Err(ApiError::database_unavailable());
    };
    let mut pending = Pending(Some(connection));
    let probe_timeout = remaining.min(state.request_timeout).min(MAX_PROBE_TIMEOUT);
    #[allow(clippy::expect_used)]
    let result = tokio::time::timeout(
        probe_timeout,
        pending
            .0
            .as_ref()
            .expect("checked-out PostgreSQL client")
            .simple_query("SELECT 1"),
    )
    .await;
    match result {
        Err(e) => {
            tracing::debug!(
                operation = "database.checkout_probe",
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            Err(ApiError::database_unavailable())
        }
        #[allow(clippy::expect_used)]
        Ok(Ok(_)) => Ok(pending.0.take().expect("checked-out PostgreSQL client")),
        Ok(Err(error)) => Err(query_error_for("database.checkout_probe", error)),
    }
}

pub(crate) async fn query_one_optional(
    state: &AppState,
    connection: Object,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
) -> Result<Option<Row>, ApiError> {
    // Dropping a query future does not cancel PostgreSQL work. Discard the
    // physical connection on timeout or outer request cancellation instead of
    // returning a busy connection to the pool.
    struct Pending(Option<Object>);
    impl Drop for Pending {
        fn drop(&mut self) {
            if let Some(connection) = self.0.take() {
                drop(Object::take(connection));
            }
        }
    }
    let deadline = request_deadline(state);
    let Some(remaining) = remaining_budget(deadline) else {
        drop(Object::take(connection));
        return Err(ApiError::database_unavailable());
    };
    let mut pending = Pending(Some(connection));
    #[allow(clippy::unwrap_used)]
    let deref = pending.0.as_ref().unwrap();
    let query_timeout = remaining.min(state.request_timeout);
    let result = tokio::time::timeout(query_timeout, deref.query_opt(sql, params)).await;
    match result {
        Err(e) => {
            tracing::debug!(
                operation = "database.query",
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            Err(ApiError::database_unavailable())
        }
        Ok(result) => {
            drop(pending.0.take()); // Complete response consumed: safe to recycle.
            result.map_err(query_error)
        }
    }
}

/// True when a statement never reached the server because the connection failed.
///
/// `is_closed` covers a cleanly detached connection; transport failures keep the
/// OS or TLS error as their cause, which is what a half-open socket after an
/// idle freeze surfaces on the first write. Value and row-shape errors
/// (`ToSql`, `FromSql`, wrong column/parameter counts) carry no transport cause
/// and stay internal: they are defects, not transport state.
pub(crate) fn is_transport_failure(error: &tokio_postgres::Error) -> bool {
    if error.is_closed() {
        return true;
    }
    if error.as_db_error().is_some() {
        return false;
    }
    match std::error::Error::source(error) {
        Some(source) => {
            source.downcast_ref::<std::io::Error>().is_some()
                || source.downcast_ref::<native_tls::Error>().is_some()
        }
        None => false,
    }
}

fn is_availability_code(code: &str) -> bool {
    code.starts_with("08") || code.starts_with("53") || matches!(code, "57P01" | "57P02" | "57P03")
}

/// Classify a database-layer failure into the public status contract.
///
/// A statement the server never saw (`transport`) or rejected for availability
/// reasons takes the retryable "database unavailable" contract [`checkout`]
/// already returns: the reader cannot fix a connection that died between
/// requests, and a 5xx is a hard failure for the client. Reporting transport
/// state as an internal error is wrong (#4732).
///
/// A statement the server did reject stays a 500: only a data or schema defect
/// produces that, and the diagnostic log records the operation label and
/// SQLSTATE so it stays attributable.
pub(crate) fn failure_status(sqlstate: Option<&str>, transport: bool) -> StatusCode {
    if transport {
        return StatusCode::SERVICE_UNAVAILABLE;
    }
    match sqlstate {
        Some(code) if is_availability_code(code) => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// Map a database-layer failure using only an operation label and SQLSTATE.
///
/// Never log SQL text, bind parameters, user identity, credentials or the
/// server's message: the label plus the SQLSTATE is enough to attribute a
/// failure without exposing reader data. The public body keeps its generic
/// redacted contract.
pub(crate) fn query_error_for(operation: &'static str, error: tokio_postgres::Error) -> ApiError {
    let sqlstate = error.as_db_error().map(|e| e.code().code());
    let transport = is_transport_failure(&error);
    match failure_status(sqlstate, transport) {
        StatusCode::SERVICE_UNAVAILABLE => {
            // Transport failures have no SQLSTATE; the cause is an OS/TLS
            // condition, never reader data.
            tracing::warn!(
                operation,
                sqlstate = sqlstate.unwrap_or("none"),
                transport,
                closed = error.is_closed(),
                "database connection unavailable"
            );
            ApiError::database_unavailable()
        }
        _ => {
            tracing::error!(
                operation,
                sqlstate = sqlstate.unwrap_or("none"),
                "database statement failed"
            );
            ApiError::Internal("Internal Server Error".to_string())
        }
    }
}

/// Map a transactional-statement failure, honoring PostgreSQL deadlock victims
/// as the retryable [`ApiError::DeadlockDetected`] variant so the bounded
/// deadlock retry in restore/undo handlers actually engages.
pub(crate) fn tx_error(error: tokio_postgres::Error) -> ApiError {
    if error.code() == Some(&tokio_postgres::error::SqlState::T_R_DEADLOCK_DETECTED) {
        ApiError::DeadlockDetected
    } else {
        query_error(error)
    }
}

pub(crate) fn query_error(error: tokio_postgres::Error) -> ApiError {
    query_error_for("database.statement", error)
}

/// Foreign/missing threads are indistinguishable; no unscoped identifier lookup.
pub async fn require_owned_thread(
    state: &AppState,
    user: AuthenticatedUser,
    id: i32,
) -> Result<(), ApiError> {
    let connection = checkout(state).await?;
    query_one_optional(
        state,
        connection,
        "SELECT id FROM threads WHERE id = $1 AND user_id = $2",
        &[&id, &user.id()],
    )
    .await?
    .ok_or(ApiError::NotFound("Thread not found".to_string()))?;
    Ok(())
}

/// Reading history is owned data, never a substitute for an access credential.
pub async fn require_owned_reading_session(
    state: &AppState,
    user: AuthenticatedUser,
    id: i32,
) -> Result<(), ApiError> {
    let connection = checkout(state).await?;
    query_one_optional(
        state,
        connection,
        "SELECT id FROM sessions WHERE id = $1 AND user_id = $2",
        &[&id, &user.id()],
    )
    .await?
    .ok_or(ApiError::NotFound("Session not found".to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use deadpool_postgres::Timeouts;

    /// Initial connection creation on a loaded CI runner can exceed a short
    /// pool timeout. Establish pool slots with a generous create timeout and
    /// inject faults with a request-scoped deadline instead.
    const CI_SAFE_POOL_TIMEOUT_MS: &str = "5000";

    /// Per-checkout override used only by tests that deliberately configure a
    /// short pool timeout to inject an acquisition fault. Holding the sole slot
    /// with these timeouts keeps the fixture deterministic on a loaded CI
    /// runner while `checkout` under test still uses the configured fault.
    fn ci_safe_timeouts() -> Timeouts {
        let timeout = Duration::from_secs(5);
        Timeouts {
            wait: Some(timeout),
            create: Some(timeout),
            recycle: Some(timeout),
        }
    }

    /// #4732: a statement that never reached the server is transport state, not
    /// an internal error. A server-rejected statement and a value/shape defect
    /// stay 500.
    #[test]
    fn transport_failures_are_retryable_but_server_rejections_are_internal() {
        // No answer from the server: the connection could not carry it.
        assert_eq!(failure_status(None, true), StatusCode::SERVICE_UNAVAILABLE);
        for code in ["08000", "08006", "53300", "57P01", "57P02", "57P03"] {
            assert_eq!(
                failure_status(Some(code), false),
                StatusCode::SERVICE_UNAVAILABLE,
                "{code} is an availability failure"
            );
        }
        // Value and row-shape defects keep the existing internal contract.
        assert_eq!(
            failure_status(None, false),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        for code in ["23503", "23514", "25006", "42703", "25P02", "57014"] {
            assert_eq!(
                failure_status(Some(code), false),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{code} is a server-rejected statement"
            );
        }
    }

    #[tokio::test]
    async fn canceled_queries_discard_connections_and_query_bugs_remain_500() {
        let url = crate::test_support::database_url().await;
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic".into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            _ => None,
        })
        .unwrap();
        let mut state = AppState::new(config).unwrap();
        let connection = checkout(&state).await.ok().unwrap();
        let error = query_one_optional(
            &state,
            connection,
            "SELECT * FROM missing_auth_test_table",
            &[],
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let connection = checkout(&state).await.ok().unwrap();
        let error = query_one_optional(&state, connection, "SELECT $1::int4", &[&"wrong type"])
            .await
            .err()
            .unwrap();
        assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let connection = checkout(&state).await.ok().unwrap();
        state.request_timeout = Duration::from_millis(20);
        let error = query_one_optional(&state, connection, "SELECT pg_sleep(5)", &[])
            .await
            .err()
            .unwrap();
        assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(state.pool.status().size, 0);
        state.request_timeout = Duration::from_secs(2);
        let connection = checkout(&state).await.ok().unwrap();
        let result = tokio::time::timeout(
            Duration::from_millis(20),
            query_one_optional(&state, connection, "SELECT pg_sleep(5)", &[]),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(state.pool.status().size, 0);
        let connection = checkout(&state).await.ok().unwrap();
        assert!(query_one_optional(&state, connection, "SELECT 1", &[])
            .await
            .ok()
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn checkout_recovers_from_transient_acquire_timeout() {
        // Issue #6039: a transient pool acquisition failure before any handler
        // statement must be recovered within the request budget.
        let url = crate::test_support::database_url().await;
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic".into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("150".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("2000".into()),
            _ => None,
        })
        .unwrap();
        let state = std::sync::Arc::new(AppState::new(config).unwrap());
        // Hold the pool's only slot with a CI-safe create timeout. The short
        // configured timeout (150 ms) still governs the `checkout` under test,
        // so its first acquisition times out transiently and its retry succeeds
        // once this fixture slot is released.
        let held = state
            .pool
            .timeout_get(&ci_safe_timeouts())
            .await
            .expect("hold sole connection with CI-safe create timeout");

        let checkout_state = std::sync::Arc::clone(&state);
        let handle = tokio::spawn(async move { checkout(&checkout_state).await });

        tokio::time::sleep(Duration::from_millis(220)).await;
        drop(held);

        let recovered = handle
            .await
            .expect("checkout task")
            .expect("checkout should recover after transient acquire timeout");
        let row = recovered
            .query_one("SELECT 1", &[])
            .await
            .expect("recovered connection should be usable");
        let value: i32 = row.get(0);
        assert_eq!(value, 1);
    }

    #[tokio::test]
    async fn checkout_reports_bounded_unavailable_after_sustained_acquire_failure() {
        let url = crate::test_support::database_url().await;
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic".into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            // A fresh PostgreSQL connection can take longer than a fault budget
            // on CI. Establish the sole slot with a generous pool timeout; the
            // exhaustion budget is injected by the scoped deadline below.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some(CI_SAFE_POOL_TIMEOUT_MS.into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("500".into()),
            _ => None,
        })
        .unwrap();
        let state = std::sync::Arc::new(AppState::new(config).unwrap());
        let _held = state.pool.get().await.expect("hold sole connection");

        let started = Instant::now();
        // The only slot stays held, so the short shared budget must report a
        // bounded 503 instead of waiting for the pool's CI-safe wait timeout.
        let error =
            scope_request_deadline(Instant::now() + Duration::from_millis(80), checkout(&state))
                .await
                .expect_err("sustained exhaustion should be unavailable");
        let elapsed = started.elapsed();
        assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(error.is_database_unavailable());
        assert!(
            elapsed < Duration::from_millis(1500),
            "exhausted recovery should be bounded, elapsed={elapsed:?}"
        );
    }

    #[tokio::test]
    async fn checkout_recovers_from_stale_server_terminated_connection() {
        let url = crate::test_support::database_url().await;
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // The fault is a server-terminated socket, not a create timeout;
            // keep setup deterministic on CI. The stale probe still drives the
            // recovery retry, bounded by the request deadline below.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some(CI_SAFE_POOL_TIMEOUT_MS.into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("3000".into()),
            _ => None,
        })
        .unwrap();
        let state = std::sync::Arc::new(AppState::new(config).unwrap());

        let stale = checkout(&state).await.expect("initial checkout");
        let pid: i32 = stale
            .query_one("SELECT pg_backend_pid()", &[])
            .await
            .expect("pid")
            .get(0);
        let killer = checkout(&state).await.expect("killer connection");
        let _ = killer
            .execute("SELECT pg_terminate_backend($1)", &[&pid])
            .await;
        drop(killer);
        drop(stale);

        let recovered = checkout(&state)
            .await
            .expect("checkout should recover from stale terminated connection");
        let row = recovered
            .query_one("SELECT 1", &[])
            .await
            .expect("recovered connection usable");
        let value: i32 = row.get(0);
        assert_eq!(value, 1);
    }

    #[tokio::test]
    async fn shared_deadline_is_not_reset_between_database_phases() {
        let url = crate::test_support::database_url().await;
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic".into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("3000".into()),
            _ => None,
        })
        .unwrap();
        let state = AppState::new(config).unwrap();
        // #6039: every layer must see the same monotonic deadline, not a fresh
        // full request timeout after a preceding auth or checkout phase.
        let deadline = Instant::now() + Duration::from_millis(300);
        let remaining = scope_request_deadline(deadline, async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            remaining_request_timeout(&state)
        })
        .await;
        assert!(
            remaining < Duration::from_millis(250),
            "remaining budget must shrink: {remaining:?}"
        );
        assert!(
            remaining > Duration::from_millis(100),
            "the budget must not be consumed by the sleep alone: {remaining:?}"
        );
        let unscoped = remaining_request_timeout(&state);
        assert!(
            unscoped >= Duration::from_millis(2900),
            "without a scope the configured timeout is the fallback: {unscoped:?}"
        );
    }

    #[tokio::test]
    async fn scoped_deadline_bounds_a_later_acquisition_without_reset() {
        let url = crate::test_support::database_url().await;
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic".into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("1000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("3000".into()),
            _ => None,
        })
        .unwrap();
        let state = AppState::new(config).unwrap();
        let _held = state.pool.get().await.expect("hold sole connection");
        let started = Instant::now();
        let error = scope_request_deadline(
            Instant::now() + Duration::from_millis(250),
            checkout(&state),
        )
        .await
        .expect_err("a later checkout must fail when the shared budget is gone");
        let elapsed = started.elapsed();
        assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            elapsed < Duration::from_millis(700),
            "the second phase must reuse the first phase's budget: {elapsed:?}"
        );
        drop(_held);
        let connection =
            scope_request_deadline(Instant::now() + Duration::from_secs(2), checkout(&state))
                .await
                .expect("a fresh request recovers automatically");
        let row = connection
            .query_one("SELECT 1", &[])
            .await
            .expect("recovered connection is usable");
        assert_eq!(row.get::<_, i32>(0), 1);
    }

    /// #6039: a permanent acquisition rejection (for example a missing
    /// database) is a defect the reader cannot fix by retrying, so neither
    /// checkout path may relabel it as retryable availability.
    #[tokio::test]
    async fn permanent_acquire_failure_is_internal_error_in_both_checkout_paths() {
        let url = crate::test_support::database_url().await;
        let missing = crate::test_support::url_with_database(
            &url,
            "comicpile_permanent_acquire_failure_test",
        );
        for recovery in [true, false] {
            let config = Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(missing.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic".into()),
                "RUST_ROLL_POOL_SIZE" => Some("1".into()),
                "RUST_ROLL_POOL_TIMEOUT_MS" => Some(CI_SAFE_POOL_TIMEOUT_MS.into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("5000".into()),
                _ => None,
            })
            .unwrap();
            let mut state = AppState::new(config).unwrap();
            state.connection_recovery = recovery;
            let started = Instant::now();
            let error = checkout(&state)
                .await
                .err()
                .expect("a missing database cannot be acquired");
            assert_eq!(
                error.status(),
                StatusCode::INTERNAL_SERVER_ERROR,
                "recovery={recovery} must not report retryable availability"
            );
            assert!(!error.is_database_unavailable(), "recovery={recovery}");
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "a permanent rejection must not be retried: recovery={recovery}"
            );
        }
    }

    #[test]
    fn acquire_error_classification_distinguishes_transient_from_closed() {
        assert!(is_transient_acquire_error(
            &deadpool_postgres::PoolError::Timeout(deadpool_postgres::TimeoutType::Wait)
        ));
        assert!(is_transient_acquire_error(
            &deadpool_postgres::PoolError::Timeout(deadpool_postgres::TimeoutType::Create)
        ));
        assert!(is_transient_acquire_error(
            &deadpool_postgres::PoolError::Timeout(deadpool_postgres::TimeoutType::Recycle)
        ));
        assert!(!is_transient_acquire_error(
            &deadpool_postgres::PoolError::Closed
        ));
    }
}
