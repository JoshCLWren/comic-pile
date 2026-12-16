//! Bounded database reads. All reading-domain lookups require verified ownership.
use crate::{auth::AuthenticatedUser, ApiError, AppState};
use axum::http::StatusCode;
use deadpool_postgres::{Object, PoolError, TimeoutType};
use std::time::{Duration, Instant};
use tokio_postgres::{types::ToSql, Row};

/// Physical connections one checkout may try before reporting unavailability.
///
/// A single idle socket is the production failure (#4732); a few attempts also
/// cover a small pool whose sockets all died in the same freeze, or a first
/// acquisition that times out before the dependency comes back (#6039). The
/// bound is shared by acquisition and probing so recovery cannot turn into an
/// unbounded connect loop or reset a fresh budget at every phase.
const CHECKOUT_ATTEMPTS: usize = 3;

/// A live database answers `SELECT 1` in milliseconds; a half-open socket hangs.
///
/// The probe is capped so a bounded recovery still fits inside the request
/// deadline instead of letting the outer middleware turn it into a generic
/// request timeout.
const MAX_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Base and ceiling of the full-jitter backoff between recovery attempts (#6039).
///
/// Tens of milliseconds are enough to let a frozen socket or a briefly
/// saturated pool recover without a retry storm; the cap keeps the whole loop
/// inside the shared request budget.
const BACKOFF_BASE: Duration = Duration::from_millis(10);
const BACKOFF_CAP: Duration = Duration::from_millis(50);

/// Secret-free classification of a database failure, used for retry decisions,
/// structured warning logs and the CI recovery matrix (#6039).
///
/// Only the transient classes are eligible for bounded recovery before a
/// handler runs. Configuration, authentication, schema, syntax and application
/// defects are permanent; a spent request budget is never retried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DbFailureClass {
    /// Waiting for a free pool slot timed out (saturation).
    Wait,
    /// Creating a new physical connection timed out.
    Create,
    /// Recycling an existing physical connection timed out.
    Recycle,
    /// A new connection could not be established (DNS/TCP/TLS/transport).
    Connect,
    /// A checked-out socket could not carry the read-only probe (stale/half-open).
    Probe,
    /// Configuration, auth, schema or application defect. Never retried.
    Permanent,
    /// The shared monotonic request budget is gone. Never retried.
    Deadline,
}

impl DbFailureClass {
    /// Stable log/matrix label. No error text, SQLSTATE payload or reader data.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Wait => "wait",
            Self::Create => "create",
            Self::Recycle => "recycle",
            Self::Connect => "connect",
            Self::Probe => "probe",
            Self::Permanent => "permanent",
            Self::Deadline => "deadline",
        }
    }
}

/// Outcome of one database phase before it is mapped to the public contract.
///
/// `ApiError` alone cannot tell a retryable wait timeout from a permanent
/// configuration error: both are 503 today. Recovery therefore carries the
/// class until the [`checkout`] boundary, where the wire contract is preserved.
#[derive(Debug)]
pub(crate) enum DbPhaseError {
    /// Eligible for another bounded attempt before any handler mutation.
    Transient(DbFailureClass),
    /// Must be reported immediately with the existing wire error.
    Permanent(ApiError),
    /// The shared request deadline expired; no more attempts are honest.
    Deadline,
}

impl DbPhaseError {
    fn api(self) -> ApiError {
        match self {
            Self::Transient(_) | Self::Deadline => request_deadline_error(),
            Self::Permanent(error) => error,
        }
    }

    fn class(&self) -> DbFailureClass {
        match self {
            Self::Transient(class) => *class,
            Self::Permanent(_) => DbFailureClass::Permanent,
            Self::Deadline => DbFailureClass::Deadline,
        }
    }

    fn retryable(&self) -> bool {
        matches!(self, Self::Transient(_))
    }
}

/// Remaining budget for one database phase (#6039): the shared request
/// deadline installed by the middleware, or the cap outside a request task.
/// Pure core: [`remaining_request_timeout_at`] over common-origin offsets.
pub(crate) fn remaining_request_timeout(cap: Duration) -> Duration {
    let now = Instant::now();
    let deadline = crate::request_deadline().map(|d| d.saturating_duration_since(now));
    remaining_request_timeout_at(cap, deadline, Duration::ZERO)
}

pub(crate) fn remaining_request_timeout_at(
    cap: Duration,
    deadline: Option<Duration>,
    now: Duration,
) -> Duration {
    deadline.map_or(cap, |deadline| cap.min(deadline.saturating_sub(now)))
}

/// Per-operation database budget: the remaining request deadline when the
/// middleware installed one, otherwise the configured cap.
pub(crate) fn db_budget(state: &AppState) -> Duration {
    let cap = crate::request_deadline().map_or(state.request_timeout, |_| Duration::MAX);
    remaining_request_timeout(cap)
}

/// Classify a per-phase timeout without mislabeling an exhausted request as a
/// dependency outage.
///
/// When the shared request deadline has passed, the honest outcome is the
/// request deadline error already used by the ingress middleware, not a
/// retryable `database_unavailable` with `Retry-After: 30`. Pool
/// wait/create/recycle and probe timeouts that still have budget left remain
/// transient unavailability (#6039).
pub(crate) fn request_deadline_error() -> ApiError {
    match crate::request_deadline() {
        Some(deadline) if deadline <= Instant::now() => ApiError::RequestTimeout,
        _ => ApiError::database_unavailable(),
    }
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
    if !state.connection_recovery {
        return acquire(state, db_budget(state))
            .await
            .map_err(DbPhaseError::api);
    }
    let started = Instant::now();
    tokio::time::timeout(db_budget(state), recover(state))
        .await
        .unwrap_or_else(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            // The outer budget is a single warning-level exhaustion event, not
            // a per-request debug breadcrumb (#6039 / A17).
            tracing::warn!(
                operation = "database.checkout",
                stage = "checkout",
                class = DbFailureClass::Deadline.as_str(),
                attempts = CHECKOUT_ATTEMPTS,
                elapsed_ms = started.elapsed().as_millis() as u64,
                remaining_ms = 0,
                "database checkout exhausted the shared request budget"
            );
            Err(DbPhaseError::Deadline)
        })
        .map_err(DbPhaseError::api)
}

/// A timeout is transient only while the shared request budget still has room.
/// Once the request deadline itself passed, the honest outcome is the ingress
/// deadline error, not a fresh retryable availability failure.
fn timeout_phase_error(operation: &'static str) -> DbPhaseError {
    tracing::debug!(operation, "preserved underlying error before mapping");
    match crate::request_deadline() {
        Some(deadline) if deadline <= Instant::now() => DbPhaseError::Deadline,
        _ => DbPhaseError::Transient(DbFailureClass::Wait),
    }
}

/// Full-jitter exponential backoff, always inside [`BACKOFF_CAP`].
///
/// Jitter spreads concurrent retrying requests so a briefly saturated pool is
/// not hit by a synchronized second wave. The delay is never longer than the
/// cap and is further clipped to the remaining request budget by
/// [`sleep_within_budget`].
fn recovery_backoff(attempt: usize) -> Duration {
    let shift = attempt.min(4) as u32;
    let ceiling = BACKOFF_BASE
        .checked_mul(1u32 << shift)
        .unwrap_or(BACKOFF_CAP)
        .min(BACKOFF_CAP);
    let nanos = u64::try_from(ceiling.as_nanos()).unwrap_or(u64::MAX).max(1);
    Duration::from_nanos(rand::random::<u64>() % nanos)
}

/// Sleep no longer than the budget actually left; false means it is spent.
async fn sleep_within_budget(delay: Duration, deadline: Instant) -> bool {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return false;
    }
    tokio::time::sleep(delay.min(remaining)).await;
    deadline > Instant::now()
}

/// One warning per failed recovery attempt, with stage, class, attempt count,
/// elapsed time and remaining budget and no reader data (#6039 / A17).
fn warn_recovery(
    stage: &'static str,
    class: DbFailureClass,
    attempt: usize,
    started: Instant,
    deadline: Instant,
    exhausted: bool,
) {
    let remaining = deadline.saturating_duration_since(Instant::now());
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let remaining_ms = if exhausted {
        0
    } else {
        remaining.as_millis() as u64
    };
    if exhausted {
        tracing::warn!(
            operation = "database.checkout",
            stage,
            class = class.as_str(),
            attempt,
            max_attempts = CHECKOUT_ATTEMPTS,
            elapsed_ms,
            remaining_ms,
            "database recovery exhausted within the shared request budget"
        );
    } else {
        tracing::warn!(
            operation = "database.checkout",
            stage,
            class = class.as_str(),
            attempt,
            max_attempts = CHECKOUT_ATTEMPTS,
            elapsed_ms,
            remaining_ms,
            "database recovery retrying within the shared request budget"
        );
    }
}

/// Replace pooled sockets that cannot carry a statement and recover transient
/// acquisition failures, bounded to one shared [`CHECKOUT_ATTEMPTS`] budget.
///
/// Both `acquire` and `probe` failures re-enter this loop; the acquisition
/// timeout is no longer an early `?` exit. Only transient classes retry, and
/// every attempt draws from the same monotonic request deadline (#6039 / A6).
async fn recover(state: &AppState) -> Result<Object, DbPhaseError> {
    let started = Instant::now();
    let deadline = started.checked_add(db_budget(state)).unwrap_or(started);
    let mut attempt = 1usize;
    loop {
        if deadline <= Instant::now() {
            return Err(DbPhaseError::Deadline);
        }
        // A genuine pool wait must not consume the entire recovery window: give
        // each remaining attempt an equal slice of the budget that is actually
        // left, reserving one slice for the final probe, backoff and handler
        // mutation (#6039 / F1). The slices therefore always sum to the original
        // budget even when every attempt times out.
        let attempts_left = CHECKOUT_ATTEMPTS.saturating_sub(attempt).saturating_add(1) as u32;
        let attempt_timeout = deadline
            .saturating_duration_since(Instant::now())
            .checked_div(attempts_left.saturating_add(1))
            .unwrap_or(Duration::ZERO)
            .min(state.request_timeout);
        if attempt_timeout.is_zero() {
            return Err(DbPhaseError::Deadline);
        }
        let connection = match acquire(state, attempt_timeout).await {
            Ok(connection) => connection,
            Err(error) => {
                let class = error.class();
                if !error.retryable() {
                    warn_recovery("acquire", class, attempt, started, deadline, true);
                    return Err(error);
                }
                if attempt >= CHECKOUT_ATTEMPTS {
                    warn_recovery("acquire", class, attempt, started, deadline, true);
                    return Err(error);
                }
                warn_recovery("acquire", class, attempt, started, deadline, false);
                if !sleep_within_budget(recovery_backoff(attempt), deadline).await {
                    return Err(DbPhaseError::Deadline);
                }
                attempt += 1;
                continue;
            }
        };
        match probe(state, connection, attempt_timeout).await {
            Ok(connection) => return Ok(connection),
            Err(error) => {
                let class = error.class();
                if !error.retryable() {
                    warn_recovery("probe", class, attempt, started, deadline, true);
                    return Err(error);
                }
                if attempt >= CHECKOUT_ATTEMPTS {
                    warn_recovery("probe", class, attempt, started, deadline, true);
                    return Err(error);
                }
                warn_recovery("probe", class, attempt, started, deadline, false);
                if !sleep_within_budget(recovery_backoff(attempt), deadline).await {
                    return Err(DbPhaseError::Deadline);
                }
                attempt += 1;
            }
        }
    }
}

/// Classify a deadpool acquisition error without leaking driver details.
///
/// Wait/create/recycle timeouts and transport failures are transient and may
/// re-enter the bounded recovery loop; a closed pool or missing runtime is a
/// configuration defect and never retried (#6039 / A10).
fn classify_pool_error(error: PoolError) -> DbPhaseError {
    match error {
        PoolError::Timeout(TimeoutType::Wait) => DbPhaseError::Transient(DbFailureClass::Wait),
        PoolError::Timeout(TimeoutType::Create) => DbPhaseError::Transient(DbFailureClass::Create),
        PoolError::Timeout(TimeoutType::Recycle) => {
            DbPhaseError::Transient(DbFailureClass::Recycle)
        }
        PoolError::Backend(error) => {
            if is_transport_failure(&error) {
                return DbPhaseError::Transient(DbFailureClass::Connect);
            }
            let api = query_error_for("database.acquire", error);
            if api.is_database_unavailable() {
                DbPhaseError::Transient(DbFailureClass::Connect)
            } else {
                DbPhaseError::Permanent(api)
            }
        }
        PoolError::Closed | PoolError::NoRuntimeSpecified | PoolError::PostCreateHook(_) => {
            // A closed pool or missing runtime is a configuration defect. The
            // wire contract stays 503, but it is never retried.
            DbPhaseError::Permanent(ApiError::database_unavailable())
        }
    }
}

/// Bounded pool acquisition; no unbounded retry loop.
///
/// The driver's own wait/create/recycle timeouts are classified separately
/// from permanent pool/configuration failures and from an exhausted shared
/// budget. Each call draws only its slice of the recovery budget, so one
/// genuine pool wait can no longer spend the whole request window before the
/// retry decision runs (#6039 / F1). Tests inject faults at this same seam so
/// the rating-incident regression is deterministic (#6039 / A24).
async fn acquire(state: &AppState, attempt_timeout: Duration) -> Result<Object, DbPhaseError> {
    #[cfg(test)]
    let injected = test_faults::next_acquire();
    // `db_budget` keeps the phase capped by the remaining shared request
    // deadline; `attempt_timeout` additionally reserves budget for later
    // attempts. A genuine timeout is spent here rather than at recover's
    // outer deadline, which leaves room for the next attempt and the mutation.
    let budget = db_budget(state).min(attempt_timeout);
    if budget.is_zero() {
        return Err(DbPhaseError::Deadline);
    }
    let outcome = tokio::time::timeout(budget, async {
        #[cfg(test)]
        if let Some(fault) = injected {
            return match fault {
                test_faults::AcquireFault::Wait => {
                    Err(DbPhaseError::Transient(DbFailureClass::Wait))
                }
                test_faults::AcquireFault::Connect => {
                    Err(DbPhaseError::Transient(DbFailureClass::Connect))
                }
                test_faults::AcquireFault::Permanent => {
                    Err(DbPhaseError::Permanent(ApiError::database_unavailable()))
                }
                test_faults::AcquireFault::Timeout => {
                    // A genuine acquisition that never completes: the enclosing
                    // per-attempt timeout fires deterministically (#6039 / F1).
                    std::future::pending::<Result<Object, DbPhaseError>>().await
                }
            };
        }
        match state.pool.get().await {
            Ok(connection) => Ok(connection),
            Err(error) => Err(classify_pool_error(error)),
        }
    })
    .await;
    match outcome {
        Err(_) => Err(timeout_phase_error("database.acquire")),
        Ok(result) => result,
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
    attempt_timeout: Duration,
) -> Result<Object, DbPhaseError> {
    struct Pending(Option<Object>);
    impl Drop for Pending {
        fn drop(&mut self) {
            if let Some(connection) = self.0.take() {
                drop(Object::take(connection));
            }
        }
    }
    let mut pending = Pending(Some(connection));
    // The probe shares the same per-attempt slice as acquisition so a hung
    // socket cannot push recovery past the reserved final slice (#6039 / F1).
    let probe_budget = db_budget(state).min(attempt_timeout).min(MAX_PROBE_TIMEOUT);
    #[cfg(test)]
    if let Some(fault) = test_faults::next_probe() {
        return match fault {
            test_faults::ProbeFault::Stale => Err(DbPhaseError::Transient(DbFailureClass::Probe)),
            test_faults::ProbeFault::Permanent => {
                Err(DbPhaseError::Permanent(ApiError::database_unavailable()))
            }
            // A half-open socket never answers. Run an inert future behind the
            // exact same deadline as the real driver probe so the bound is
            // exercised deterministically, without a live TCP proxy or a
            // wall-clock race against a shared CI runner.
            test_faults::ProbeFault::Hung => {
                match tokio::time::timeout(probe_budget, std::future::pending::<()>()).await {
                    Err(_) => Err(timeout_phase_error("database.probe")),
                    Ok(()) => Err(DbPhaseError::Transient(DbFailureClass::Probe)),
                }
            }
        };
    }
    #[allow(clippy::expect_used)]
    let result = tokio::time::timeout(
        probe_budget,
        pending
            .0
            .as_ref()
            .expect("checked-out PostgreSQL client")
            .simple_query("SELECT 1"),
    )
    .await;
    match result {
        Err(_) => Err(timeout_phase_error("database.probe")),
        #[allow(clippy::expect_used)]
        Ok(Ok(_)) => Ok(pending.0.take().expect("checked-out PostgreSQL client")),
        Ok(Err(error)) => {
            let api = query_error_for("database.checkout_probe", error);
            if api.is_database_unavailable() {
                Err(DbPhaseError::Transient(DbFailureClass::Probe))
            } else {
                Err(DbPhaseError::Permanent(api))
            }
        }
    }
}

/// Deterministic fault injection available to crate tests only.
///
/// Faults are task-local so concurrent tests and requests never share them;
/// the handler task installed by `bound_request` sees the same scope. The
/// attempt counter lets tests assert that permanent errors are *not* retried.
#[cfg(test)]
pub(crate) mod test_faults {
    use super::{DbFailureClass, DbPhaseError};
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::future::Future;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// Transient acquisition faults mirroring the production classes.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum AcquireFault {
        /// Pool wait timeout (saturation).
        Wait,
        /// New connection could not be established.
        Connect,
        /// A genuine pool wait that runs out the per-attempt timeout (#6039/F1).
        Timeout,
        /// Permanent configuration/acquisition failure.
        Permanent,
    }

    /// Probe faults mirroring a stale socket, a half-open socket and a
    /// permanent failure.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum ProbeFault {
        /// Stale/half-open socket; the connection must be discarded.
        Stale,
        /// A socket that never answers; the per-attempt deadline must bound it.
        Hung,
        /// Permanent probe failure.
        Permanent,
    }

    struct Faults {
        acquire: RefCell<VecDeque<Option<AcquireFault>>>,
        probe: RefCell<VecDeque<Option<ProbeFault>>>,
        attempts: Arc<AtomicUsize>,
    }

    tokio::task_local! {
        static INJECTED: Faults;
    }

    /// Run `future` with ordered acquire/probe faults injected at the shared
    /// seams. Every acquisition counts toward `attempts`, including successes.
    pub(crate) async fn scope<F: Future>(
        acquire: Vec<Option<AcquireFault>>,
        probe: Vec<Option<ProbeFault>>,
        attempts: Arc<AtomicUsize>,
        future: F,
    ) -> F::Output {
        INJECTED
            .scope(
                Faults {
                    acquire: RefCell::new(acquire.into()),
                    probe: RefCell::new(probe.into()),
                    attempts,
                },
                future,
            )
            .await
    }

    pub(super) fn next_acquire() -> Option<AcquireFault> {
        INJECTED
            .try_with(|faults| {
                faults.attempts.fetch_add(1, Ordering::SeqCst);
                faults.acquire.borrow_mut().pop_front().flatten()
            })
            .ok()
            .flatten()
    }

    pub(super) fn next_probe() -> Option<ProbeFault> {
        INJECTED
            .try_with(|faults| faults.probe.borrow_mut().pop_front().flatten())
            .ok()
            .flatten()
    }

    /// Map an injected fault through the same boundaries as production code.
    pub(crate) fn as_phase_error(fault: AcquireFault) -> DbPhaseError {
        match fault {
            AcquireFault::Wait => DbPhaseError::Transient(DbFailureClass::Wait),
            AcquireFault::Connect | AcquireFault::Timeout => {
                DbPhaseError::Transient(DbFailureClass::Connect)
            }
            AcquireFault::Permanent => {
                DbPhaseError::Permanent(crate::ApiError::database_unavailable())
            }
        }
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
    let mut pending = Pending(Some(connection));
    #[allow(clippy::unwrap_used)]
    let deref = pending.0.as_ref().unwrap();
    let result = tokio::time::timeout(db_budget(state), deref.query_opt(sql, params)).await;
    match result {
        Err(e) => {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            Err(request_deadline_error())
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
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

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

    #[test]
    fn database_budget_shrinks_with_the_shared_request_deadline() {
        let cap = Duration::from_secs(10);
        let ms = Duration::from_millis;
        // (deadline, now, expected) over synthetic offsets from one origin.
        let cases: [(Option<Duration>, Duration, Duration); 7] = [
            (None, Duration::from_secs(999), cap),
            (Some(ms(80)), Duration::ZERO, ms(80)),
            (Some(ms(80)), ms(25), ms(55)),
            (Some(ms(80)), ms(80), Duration::ZERO),
            (Some(ms(80)), Duration::from_secs(1), Duration::ZERO),
            (Some(Duration::from_secs(60)), Duration::ZERO, cap),
            (
                Some(Duration::from_secs(60)),
                Duration::from_secs(55),
                Duration::from_secs(5),
            ),
        ];
        for (deadline, now, expected) in cases {
            assert_eq!(remaining_request_timeout_at(cap, deadline, now), expected);
        }
        // Shrink identity: advancing now by 25ms removes exactly 25ms.
        let at_start = remaining_request_timeout_at(cap, Some(ms(80)), Duration::ZERO);
        let after = remaining_request_timeout_at(cap, Some(ms(80)), ms(25));
        assert_eq!(after, at_start - ms(25));
    }

    #[tokio::test]
    async fn database_budget_never_exceeds_the_configured_cap() {
        let long_request = Instant::now() + Duration::from_secs(60);
        crate::REQUEST_DEADLINE
            .scope(long_request, async {
                assert_eq!(
                    remaining_request_timeout(Duration::from_millis(5)),
                    Duration::from_millis(5)
                );
            })
            .await;
    }

    #[tokio::test]
    async fn expired_request_deadline_leaves_no_database_budget() {
        let expired = Instant::now() - Duration::from_secs(1);
        crate::REQUEST_DEADLINE
            .scope(expired, async {
                assert_eq!(
                    remaining_request_timeout(Duration::from_secs(10)),
                    Duration::ZERO
                );
                assert!(matches!(request_deadline_error(), ApiError::RequestTimeout));
            })
            .await;
        // A timeout with budget still left is a transient dependency failure.
        assert!(request_deadline_error().is_database_unavailable());
    }

    /// #6039 / A12: jittered backoff is bounded so retries cannot amplify a
    /// slow dependency into a long request or a synchronized second wave.
    #[test]
    fn recovery_backoff_stays_inside_its_ceiling() {
        for attempt in 1..=8 {
            for _ in 0..200 {
                let delay = recovery_backoff(attempt);
                assert!(delay <= BACKOFF_CAP, "backoff {delay:?} exceeded its cap");
            }
        }
        assert_eq!(DbFailureClass::Wait.as_str(), "wait");
        assert_eq!(DbFailureClass::Create.as_str(), "create");
        assert_eq!(DbFailureClass::Recycle.as_str(), "recycle");
        assert_eq!(DbFailureClass::Connect.as_str(), "connect");
        assert_eq!(DbFailureClass::Probe.as_str(), "probe");
        assert_eq!(DbFailureClass::Permanent.as_str(), "permanent");
        assert_eq!(DbFailureClass::Deadline.as_str(), "deadline");
        for fault in [
            test_faults::AcquireFault::Wait,
            test_faults::AcquireFault::Connect,
            test_faults::AcquireFault::Timeout,
        ] {
            assert!(test_faults::as_phase_error(fault).retryable());
        }
        assert!(!test_faults::as_phase_error(test_faults::AcquireFault::Permanent).retryable());
    }

    /// #6039 / A10: driver timeout variants are transient; a closed pool is a
    /// permanent configuration defect and must never re-enter the retry loop.
    #[test]
    fn pool_acquisition_timeout_classes_are_retryable_but_closed_pool_is_not() {
        for timeout in [TimeoutType::Wait, TimeoutType::Create, TimeoutType::Recycle] {
            let class = match timeout {
                TimeoutType::Wait => DbFailureClass::Wait,
                TimeoutType::Create => DbFailureClass::Create,
                TimeoutType::Recycle => DbFailureClass::Recycle,
            };
            assert_eq!(DbPhaseError::Transient(class).class(), class);
            assert!(DbPhaseError::Transient(class).retryable());
        }
        let closed = DbPhaseError::Permanent(ApiError::database_unavailable());
        assert!(!closed.retryable());
        assert_eq!(closed.class(), DbFailureClass::Permanent);
        let deadline = DbPhaseError::Deadline;
        assert!(!deadline.retryable());
        assert_eq!(deadline.class(), DbFailureClass::Deadline);
    }

    /// A6/A24/A25: an acquisition that fails before any handler statement is
    /// now retried inside the same budget, and a stale probe socket is
    /// replaced. The request succeeds without replaying handler SQL.
    #[tokio::test]
    async fn transient_acquire_and_probe_failures_recover_in_one_checkout() {
        let state = crate::test_support::test_state(4).await.unwrap();
        let _guard = crate::test_support::reset_for_test(&state).await;
        let attempts = Arc::new(AtomicUsize::new(0));
        let connection = test_faults::scope(
            vec![Some(test_faults::AcquireFault::Wait), None],
            vec![Some(test_faults::ProbeFault::Stale), None],
            attempts.clone(),
            checkout(&state),
        )
        .await
        .expect("transient faults must recover before the handler runs");
        drop(connection);
        // attempt 1: acquire timeout; attempt 2: acquire ok + stale probe;
        // attempt 3: acquire ok + probe ok. No extra acquisitions were made.
        assert_eq!(attempts.load(Ordering::SeqCst), CHECKOUT_ATTEMPTS);
    }

    /// A half-open probe socket must be bounded by the per-attempt deadline and
    /// discard its physical connection instead of wedging the pool. The injected
    /// hung future exercises the real `probe` timeout seam deterministically: no
    /// live TCP proxy and no wall-clock race against a shared CI runner.
    #[tokio::test]
    async fn a_hung_probe_is_bounded_and_discards_the_physical_connection() {
        let state = crate::test_support::test_state(2).await.unwrap();
        let _guard = crate::test_support::reset_for_test(&state).await;
        // Warm the single pooled slot so recovery must replace a socket.
        drop(checkout(&state).await.expect("warm connection"));

        let attempts = Arc::new(AtomicUsize::new(0));
        let connection = test_faults::scope(
            vec![None, None],
            vec![Some(test_faults::ProbeFault::Hung), None],
            attempts.clone(),
            checkout(&state),
        )
        .await
        .expect("a hung probe must be bounded and replaced inside the budget");
        drop(connection);
        // One acquisition per attempt: the hung socket was discarded and a
        // fresh physical connection carried the successful probe.
        assert_eq!(attempts.load(Ordering::SeqCst), 2);

        // The discarded slot must not wedge the pool: later checkouts still work.
        drop(
            checkout(&state)
                .await
                .expect("checkout after a discarded hung connection"),
        );
    }

    /// A10/A22/A25: a permanent configuration error is reported immediately
    /// and is never retried, even though it shares the retryable 503 envelope.
    #[tokio::test]
    async fn permanent_acquire_failure_is_not_retried() {
        let state = crate::test_support::test_state(2).await.unwrap();
        let _guard = crate::test_support::reset_for_test(&state).await;
        let attempts = Arc::new(AtomicUsize::new(0));
        let error = test_faults::scope(
            vec![Some(test_faults::AcquireFault::Permanent)],
            vec![],
            attempts.clone(),
            checkout(&state),
        )
        .await
        .expect_err("permanent failures must surface");
        assert!(error.is_database_unavailable());
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    /// A22: a permanent probe failure is surfaced immediately and never
    /// re-probed, unlike a stale socket which is discarded and replaced.
    #[tokio::test]
    async fn permanent_probe_failure_is_not_retried() {
        let state = crate::test_support::test_state(2).await.unwrap();
        let _guard = crate::test_support::reset_for_test(&state).await;
        let attempts = Arc::new(AtomicUsize::new(0));
        let error = test_faults::scope(
            vec![None],
            vec![Some(test_faults::ProbeFault::Permanent)],
            attempts.clone(),
            checkout(&state),
        )
        .await
        .expect_err("permanent probe failures must surface");
        assert!(error.is_database_unavailable());
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    /// A12/A25: a sustained transient outage is bounded by the attempt budget
    /// and classifies as retryable unavailability, not an indefinite wait.
    #[tokio::test]
    async fn sustained_transient_acquire_failure_exhausts_the_budget() {
        let state = crate::test_support::test_state(2).await.unwrap();
        let _guard = crate::test_support::reset_for_test(&state).await;
        let attempts = Arc::new(AtomicUsize::new(0));
        let error = test_faults::scope(
            vec![Some(test_faults::AcquireFault::Connect); CHECKOUT_ATTEMPTS + 4],
            vec![],
            attempts.clone(),
            checkout(&state),
        )
        .await
        .expect_err("a sustained outage must not succeed");
        assert!(error.is_database_unavailable());
        assert_eq!(attempts.load(Ordering::SeqCst), CHECKOUT_ATTEMPTS);
    }

    /// A21/A25: real pool contention (a single-slot pool whose only socket is
    /// held) times out within the shared budget and recovers automatically
    /// once the dependency becomes available again.
    #[tokio::test]
    async fn pool_contention_times_out_then_recovers() {
        let mut state = crate::test_support::test_state(1).await.unwrap();
        let _guard = crate::test_support::reset_for_test(&state).await;
        let held = checkout(&state).await.expect("initial connection");
        Arc::get_mut(&mut state).unwrap().request_timeout = Duration::from_millis(120);
        let timeout = checkout(&state).await.expect_err("single slot is held");
        assert!(timeout.is_database_unavailable() || matches!(timeout, ApiError::RequestTimeout));
        drop(held);
        Arc::get_mut(&mut state).unwrap().request_timeout = Duration::from_secs(2);
        let recovered = checkout(&state).await.expect("pool slot released");
        drop(recovered);
    }
}

/// #6039 / A20-A26: table-driven fault injection through the real router.
///
/// Every representative route family runs the same fault matrix at the shared
/// acquire/probe seams. Successful recovery must produce exactly the family's
/// durable effects; permanent and sustained failures must produce none and
/// must not spend more than the bounded checkout budget. No endpoint-specific
/// retry path or parallel handler is involved.
#[cfg(test)]
mod resilience_matrix_tests {
    use super::{checkout, test_faults, CHECKOUT_ATTEMPTS};
    use crate::{router, test_support};
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio_postgres::Client;
    use tower::ServiceExt;

    const USERNAME: &str = "resilience-reader";
    const CSRF: &str = "resilience-csrf";
    const RATING_KEY: &str = "resilience-rating-0001";
    const DICE_KEY: &str = "resilience-dice-0001";

    /// Canonical-schema fixture shared by every table case (DML only).
    const SEED: &str = r#"
        INSERT INTO users (id, username) VALUES (1, 'resilience-reader');
        INSERT INTO threads
            (id, user_id, title, status, issues_remaining, reading_progress,
             queue_position, queue_position_is_manual, is_blocked, total_issues)
        VALUES (10, 1, 'Resilience run', 'active', 2, 'in_progress', 1,
                false, false, 2);
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (101, 10, '1', 'unread', now(), 1),
               (102, 10, '2', 'unread', now(), 2);
        UPDATE threads SET next_unread_issue_id = 101 WHERE id = 10;
        INSERT INTO sessions
            (id, user_id, pending_thread_id, pending_issue_id, started_at, start_die,
             pending_thread_updated_at)
        VALUES (1, 1, 10, 101, '2026-10-01T00:00:00Z', 6, now());
    "#;

    #[derive(Debug, Clone, Copy)]
    enum Family {
        Auth,
        Read,
        SimpleWrite,
        TransactionalWrite,
        Roll,
    }

    impl Family {
        const fn label(self) -> &'static str {
            match self {
                Self::Auth => "auth",
                Self::Read => "read-query",
                Self::SimpleWrite => "simple-mutation",
                Self::TransactionalWrite => "transactional-mutation",
                Self::Roll => "roll",
            }
        }

        fn request(self, token: &str, key: &str) -> Request<Body> {
            let (method, uri, body) = match self {
                Self::Auth => ("GET", "/api/v2/auth/me", String::new()),
                Self::Read => ("GET", "/api/v2/issues/101", String::new()),
                Self::SimpleWrite => (
                    "PUT",
                    "/api/v2/reading-mode",
                    r#"{"source":"manual","bandwidth":"balanced","intent":"momentum"}"#.into(),
                ),
                Self::TransactionalWrite => (
                    "PATCH",
                    "/api/v2/issues/101",
                    format!(
                        r#"{{"status":"read","rating":4.5,"idempotency_key":"{key}","source":"roll_offer"}}"#
                    ),
                ),
                Self::Roll => (
                    "POST",
                    "/api/v2/roll/dice-command",
                    format!(r#"{{"kind":"manual_select","die":12,"idempotency_key":"{key}"}}"#),
                ),
            };
            Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .header("cookie", format!("csrf_token={CSRF}"))
                .header("x-csrf-token", CSRF)
                .body(Body::from(body))
                .unwrap()
        }
    }

    const FAMILIES: &[Family] = &[
        Family::Auth,
        Family::Read,
        Family::SimpleWrite,
        Family::TransactionalWrite,
        Family::Roll,
    ];

    #[derive(Clone, Copy)]
    struct FaultCase {
        name: &'static str,
        /// Successful acquisitions before the first injected failure. `0` is
        /// the auth checkout; `1` is the handler's first checkout, before any
        /// mutation can run.
        skip: usize,
        fault: test_faults::AcquireFault,
        /// A stale socket seen by the next successful acquisition.
        stale_probe: bool,
        /// Keep injecting the acquisition fault until the budget is spent.
        sustained: bool,
        expected_status: StatusCode,
        /// Exact acquisition count; `None` only requires recovery (>= 3).
        expected_attempts: Option<usize>,
    }

    const CASES: &[FaultCase] = &[
        FaultCase {
            name: "auth_checkout_transient_recovers",
            skip: 0,
            fault: test_faults::AcquireFault::Connect,
            stale_probe: true,
            sustained: false,
            expected_status: StatusCode::OK,
            expected_attempts: None,
        },
        FaultCase {
            name: "pre_write_handler_checkout_transient_recovers",
            skip: 1,
            fault: test_faults::AcquireFault::Wait,
            stale_probe: true,
            sustained: false,
            expected_status: StatusCode::OK,
            expected_attempts: None,
        },
        FaultCase {
            name: "sustained_outage_is_bounded",
            skip: 1,
            fault: test_faults::AcquireFault::Connect,
            stale_probe: false,
            sustained: true,
            expected_status: StatusCode::SERVICE_UNAVAILABLE,
            expected_attempts: Some(1 + CHECKOUT_ATTEMPTS),
        },
        FaultCase {
            name: "permanent_error_is_not_retried",
            skip: 1,
            fault: test_faults::AcquireFault::Permanent,
            stale_probe: false,
            sustained: false,
            expected_status: StatusCode::SERVICE_UNAVAILABLE,
            expected_attempts: Some(2),
        },
    ];

    fn token(label: &str) -> String {
        let now = jsonwebtoken::get_current_timestamp();
        let claims = json!({
            "sub": USERNAME,
            "jti": label,
            "type": "access",
            "iat": now,
            "exp": now + 3600,
            "pc": 0,
        });
        jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(test_support::TEST_JWT_SECRET.as_bytes())
                .unwrap(),
        )
        .unwrap()
    }

    async fn connect(url: &str) -> Client {
        let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
            .await
            .expect("disposable PostgreSQL");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
    }

    /// Durable-state and duplicate-effect assertions for one route family.
    async fn assert_effects(client: &Client, family: Family, success: bool) {
        // Rating events only: #4350 reading-mode transitions share this table as `reading_mode` events.
        let events: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM events WHERE user_id = 1 AND type <> 'reading_mode'",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        match family {
            Family::Auth | Family::Read => {
                assert_eq!(events, 0, "{} is read-only", family.label());
            }
            Family::SimpleWrite => {
                // #3230: the mode transition is a `reading_mode` event; the
                // legacy session row is inert and is never written.
                let mode = client
                    .query_opt(
                        "SELECT context->>'bandwidth', context->>'intent',
                                context->>'source'
                         FROM events WHERE user_id = 1 AND type = 'reading_mode'
                         ORDER BY id DESC LIMIT 1",
                        &[],
                    )
                    .await
                    .unwrap();
                let row = client
                    .query_one(
                        "SELECT reading_bandwidth, reading_intent FROM sessions WHERE id = 1",
                        &[],
                    )
                    .await
                    .unwrap();
                let bandwidth: Option<String> = row.get(0);
                let intent: Option<String> = row.get(1);
                if success {
                    let mode = mode.expect("a successful mode write records its event");
                    assert_eq!(
                        mode.get::<_, Option<String>>(0).as_deref(),
                        Some("balanced")
                    );
                    assert_eq!(
                        mode.get::<_, Option<String>>(1).as_deref(),
                        Some("momentum")
                    );
                    assert_eq!(mode.get::<_, Option<String>>(2).as_deref(), Some("manual"));
                    assert_eq!(bandwidth, None, "the legacy row is inert");
                    assert_eq!(intent, None, "the legacy row is inert");
                } else {
                    assert!(mode.is_none(), "a failed write left no mode event");
                    assert_eq!(bandwidth, None, "a failed write left no mode change");
                    assert_eq!(intent, None, "a failed write left no mode change");
                }
                assert_eq!(events, 0, "reading mode must not create rating events");
            }
            Family::TransactionalWrite => {
                let status: String = client
                    .query_one("SELECT status FROM issues WHERE id = 101", &[])
                    .await
                    .unwrap()
                    .get(0);
                let keyed: i64 = client
                    .query_one(
                        "SELECT COUNT(*) FROM events WHERE context->>'issue_command_key' = $1",
                        &[&RATING_KEY],
                    )
                    .await
                    .unwrap()
                    .get(0);
                let snapshots: i64 = client
                    .query_one("SELECT COUNT(*) FROM snapshots WHERE user_id = 1", &[])
                    .await
                    .unwrap()
                    .get(0);
                if success {
                    assert_eq!(status, "read");
                    assert_eq!(keyed, 1, "exactly one logical rating/read event");
                    assert_eq!(snapshots, 1, "exactly one undo point");
                } else {
                    assert_eq!(status, "unread", "a failed write left no issue progress");
                    assert_eq!(keyed, 0, "a failed write left no event");
                    assert_eq!(snapshots, 0, "a failed write left no undo point");
                }
            }
            Family::Roll => {
                let keyed: i64 = client
                    .query_one(
                        "SELECT COUNT(*) FROM events WHERE context->>'dice_command_key' = $1",
                        &[&DICE_KEY],
                    )
                    .await
                    .unwrap()
                    .get(0);
                assert_eq!(keyed, i64::from(success), "die command is exactly-once");
            }
        }
    }

    #[tokio::test]
    async fn route_families_recover_or_fail_bounded_with_correct_durable_state() {
        let state = test_support::test_state(6).await.unwrap();
        let _guard = test_support::reset_for_test(&state).await;
        let url = test_support::database_url().await;
        let app = router(state.clone());

        for &family in FAMILIES {
            for (case_index, case) in CASES.iter().enumerate() {
                let label = format!("{}:{}:{}", family.label(), case_index, case.name);
                test_support::reset(&state).await;
                let client = connect(&url).await;
                client.batch_execute(SEED).await.unwrap();

                let mut acquire = vec![None; case.skip];
                if case.sustained {
                    acquire.extend(std::iter::repeat_n(Some(case.fault), CHECKOUT_ATTEMPTS + 2));
                } else {
                    acquire.push(Some(case.fault));
                }
                let probe = if case.stale_probe {
                    let mut queue = vec![None; case.skip];
                    queue.push(Some(test_faults::ProbeFault::Stale));
                    queue
                } else {
                    Vec::new()
                };
                let attempts = Arc::new(AtomicUsize::new(0));
                let response = test_faults::scope(
                    acquire,
                    probe,
                    attempts.clone(),
                    app.clone().oneshot(family.request(
                        &token(&label),
                        if family.label() == "roll" {
                            DICE_KEY
                        } else {
                            RATING_KEY
                        },
                    )),
                )
                .await
                .unwrap();
                let observed = attempts.load(Ordering::SeqCst);
                assert_eq!(
                    response.status(),
                    case.expected_status,
                    "{label}: expected {} got {}",
                    case.expected_status,
                    response.status()
                );
                match case.expected_attempts {
                    Some(expected) => assert_eq!(observed, expected, "{label}: attempt budget"),
                    None => assert!(observed >= 3, "{label}: recovery used {observed} attempts"),
                }
                assert_effects(&client, family, case.expected_status == StatusCode::OK).await;
                drop(client);
            }
        }
    }

    /// #6039 / F1 / A15 / A24: a *genuine* pool-acquisition timeout (not an
    /// instantaneous injected error) consumes only one slice of the shared
    /// budget. The next acquisition and the rating handler both complete in the
    /// original HTTP request with exactly-once durable effects. This is the
    /// production 2002 ms case that the earlier instantaneous fault missed.
    #[tokio::test]
    async fn genuine_acquire_timeout_recovers_in_original_request() {
        let mut state = test_support::test_state(6).await.unwrap();
        let _guard = test_support::reset_for_test(&state).await;
        // A short request budget keeps the genuine timeout deterministic and
        // fast while preserving the same per-attempt slicing as production.
        Arc::get_mut(&mut state).unwrap().request_timeout = Duration::from_millis(600);
        let url = test_support::database_url().await;
        let app = router(state.clone());
        test_support::reset(&state).await;
        let client = connect(&url).await;
        client.batch_execute(SEED).await.unwrap();

        let attempts = Arc::new(AtomicUsize::new(0));
        // Slot 0 is the auth checkout; slot 1 is the handler's first checkout,
        // which hangs until its per-attempt slice expires.
        let acquire = vec![None, Some(test_faults::AcquireFault::Timeout)];
        let response = test_faults::scope(
            acquire,
            Vec::new(),
            attempts.clone(),
            app.clone().oneshot(
                Family::TransactionalWrite.request(&token("genuine-acquire-timeout"), RATING_KEY),
            ),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            attempts.load(Ordering::SeqCst) >= 3,
            "auth + timed-out acquire + successful acquire"
        );
        assert_effects(&client, Family::TransactionalWrite, true).await;
        drop(client);
    }

    /// #6039 / A11/A22/A26: when a commit succeeds but the response is lost,
    /// replaying the same key must report the receipt and never write a second
    /// event, undo point or rating effect. Table-driven across both write
    /// families that expose an idempotency key.
    #[tokio::test]
    async fn ambiguous_commit_replay_is_exactly_once_across_write_families() {
        let state = test_support::test_state(6).await.unwrap();
        let _guard = test_support::reset_for_test(&state).await;
        let url = test_support::database_url().await;
        let app = router(state.clone());

        for &(family, key, effect_sql) in &[
            (
                Family::TransactionalWrite,
                RATING_KEY,
                "SELECT COUNT(*) FROM events WHERE context->>'issue_command_key' = $1",
            ),
            (
                Family::Roll,
                DICE_KEY,
                "SELECT COUNT(*) FROM events WHERE context->>'dice_command_key' = $1",
            ),
        ] {
            test_support::reset(&state).await;
            let client = connect(&url).await;
            client.batch_execute(SEED).await.unwrap();

            let first = app
                .clone()
                .oneshot(family.request(&token("ambiguous-commit"), key))
                .await
                .unwrap();
            assert_eq!(first.status(), StatusCode::OK);
            // Durable commit happened, but the client never consumed the
            // response: this is the ambiguous commit / response-loss boundary.
            drop(first);

            let replay = app
                .clone()
                .oneshot(family.request(&token("ambiguous-replay"), key))
                .await
                .unwrap();
            assert_eq!(replay.status(), StatusCode::OK);
            let body = axum::body::to_bytes(replay.into_body(), 16 * 1024)
                .await
                .unwrap();
            let value: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(value["replayed"], true, "{:?} must report a replay", family);
            let effects: i64 = client.query_one(effect_sql, &[&key]).await.unwrap().get(0);
            assert_eq!(effects, 1, "{} committed exactly once", family.label());
            if let Family::TransactionalWrite = family {
                let snapshots: i64 = client
                    .query_one("SELECT COUNT(*) FROM snapshots WHERE user_id = 1", &[])
                    .await
                    .unwrap()
                    .get(0);
                assert_eq!(snapshots, 1, "response loss created no second undo point");
            }
            drop(client);
        }
    }

    /// #6039 / A11/A21: cancellation at each database phase discards the
    /// physical socket instead of returning a busy or half-executed connection
    /// to the pool, and the next checkout recovers automatically.
    #[tokio::test]
    async fn cancellation_discards_connections_for_each_database_phase() {
        let state = test_support::test_state(1).await.unwrap();
        let _guard = test_support::reset_for_test(&state).await;
        let phases = [
            (
                "auth_lookup",
                "SELECT pg_sleep(5), (SELECT COUNT(*) FROM users)",
            ),
            (
                "read_query",
                "SELECT pg_sleep(5), (SELECT COUNT(*) FROM issues)",
            ),
            (
                "mutation",
                "SELECT pg_sleep(5), (SELECT COUNT(*) FROM sessions)",
            ),
            (
                "transaction_probe",
                "SELECT pg_sleep(5), (SELECT COUNT(*) FROM events)",
            ),
        ];
        for (phase, sql) in phases {
            let connection = checkout(&state).await.expect("fresh connection");
            let cancelled = tokio::time::timeout(
                std::time::Duration::from_millis(20),
                super::query_one_optional(&state, connection, sql, &[]),
            )
            .await;
            assert!(
                cancelled.is_err(),
                "{phase} must be cancelled deterministically"
            );
            assert_eq!(
                state.pool.status().size,
                0,
                "{phase} must discard its connection on cancellation"
            );
            let recovered = checkout(&state)
                .await
                .expect("pool recovers after cancellation");
            drop(recovered);
        }
    }
}
