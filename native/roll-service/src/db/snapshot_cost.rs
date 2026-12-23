//! PostgreSQL result payload cost for the shared reading-snapshot reads.
//!
//! This is deliberately a lower bound on request DB transfer, not socket,
//! TLS, or Neon billing bytes. Other statements and protocol framing do not
//! contribute. Never retain or emit SQL, parameters, or values here.

use crate::ApiError;
use std::{
    cell::Cell, collections::BTreeMap, error::Error, future::Future,
    sync::{Arc, Mutex, OnceLock}, time::{Duration, Instant},
};
use tokio_postgres::{
    types::{FromSql, Type},
    Row,
};

/// The measured projection queries and their binary result payload sizes.
///
/// The SQL-backed integration fixture (`tests/support/snapshot_loads.rs`)
/// reuses these exact counters instead of building a second one (#7779).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotCost {
    pub result_bytes: u64,
    pub queries: u64,
}

tokio::task_local! {
    static COST: Cell<SnapshotCost>;
}

/// Run one request with an isolated accumulator in the request future.
pub async fn measure<T>(request: impl Future<Output = T>) -> (T, SnapshotCost) {
    COST.scope(Cell::default(), async {
        let result = request.await;
        (result, COST.with(Cell::get))
    })
    .await
}

/// The driver has already received these bytes; count their length without
/// copying their contents or asking Postgres to run another query.
struct WireLength(u64);

impl<'a> FromSql<'a> for WireLength {
    fn from_sql(_ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Self(raw.len() as u64))
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }
}

fn record(cost: &Cell<SnapshotCost>, result_bytes: u64) {
    let previous = cost.get();
    cost.set(SnapshotCost {
        result_bytes: previous.result_bytes.saturating_add(result_bytes),
        queries: previous.queries.saturating_add(1),
    });
}

/// Read the snapshot projection and account for its single returned row.
/// SQL NULL contributes zero payload bytes; protocol metadata is excluded.
pub(crate) fn read_projection(row: &Row) -> Result<String, ApiError> {
    let _ = COST.try_with(|cost| {
        let bytes = (0..row.len())
            .filter_map(|column| row.try_get::<_, Option<WireLength>>(column).ok().flatten())
            .map(|length| length.0)
            .fold(0_u64, u64::saturating_add);
        record(cost, bytes);
    });
    row.try_get(0).map_err(super::query_error)
}

/// Hourly aggregation of measured per-request DB bytes.
///
/// Records one entry per completed request (route, measured bytes and
/// queries) and, once an hour has elapsed since the window opened, emits a
/// single structured summary naming the top routes by bytes, then resets the
/// window. Purely in-process log aggregation: no storage and no new tables.
///
/// The bytes recorded here are the bytes [`read_projection`] measures — the
/// reading-snapshot result payload. This is the safe aggregation #7743
/// deferred; it is not total Postgres/network traffic.
const HOURLY_WINDOW: Duration = Duration::from_secs(60 * 60);

/// Accumulated bytes and queries for one route within the current window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RouteBytes {
    bytes: u64,
    queries: u64,
}

impl RouteBytes {
    fn add(&mut self, bytes: u64, queries: u64) {
        self.bytes = self.bytes.saturating_add(bytes);
        self.queries = self.queries.saturating_add(queries);
    }
}

/// One hour's worth of per-route DB byte accumulation.
struct HourlyBucket {
    started: Instant,
    routes: BTreeMap<String, RouteBytes>,
    total_bytes: u64,
    total_queries: u64,
}

impl HourlyBucket {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            routes: BTreeMap::new(),
            total_bytes: 0,
            total_queries: 0,
        }
    }

    #[cfg(test)]
    fn new_at(started: Instant) -> Self {
        Self {
            started,
            routes: BTreeMap::new(),
            total_bytes: 0,
            total_queries: 0,
        }
    }

    fn record(&mut self, route: &str, bytes: u64, queries: u64) {
        self.routes
            .entry(route.to_owned())
            .or_default()
            .add(bytes, queries);
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.total_queries = self.total_queries.saturating_add(queries);
    }
}

/// Emits one summary line per hour, top routes by bytes.
pub struct HourlyAggregator {
    inner: Arc<Mutex<HourlyBucket>>,
}

impl Default for HourlyAggregator {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HourlyBucket::new())),
        }
    }
}

#[cfg(test)]
impl HourlyAggregator {
    fn new_at(started: Instant) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HourlyBucket::new_at(started))),
        }
    }
}

impl HourlyAggregator {
    /// Add one completed request's measured bytes to the current window.
    pub fn record(&self, route: &str, bytes: u64, queries: u64) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.record(route, bytes, queries);
    }

    /// Return the routes in descending byte order (tests only).
    #[cfg(test)]
    pub fn top_routes(&self, n: usize) -> Vec<(String, u64)> {
        let inner = self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut routes: Vec<(String, u64)> = inner
            .routes
            .iter()
            .map(|(route, rb)| (route.clone(), rb.bytes))
            .collect();
        routes.sort_by_key(|a| std::cmp::Reverse(a.1));
        routes.into_iter().take(n).collect()
    }

    /// If an hour has elapsed since the window opened, log the top routes by
    /// bytes and reset the window. Returns `true` when a summary was emitted.
    /// `now` is the current instant (`Instant::now()` in production, synthetic
    /// in tests).
    pub fn emit_if_due(&self, now: Instant) -> bool {
        let (total_bytes, total_queries, window_ms, top) = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if now.duration_since(inner.started) < HOURLY_WINDOW {
                return false;
            }
            let total_bytes = inner.total_bytes;
            let total_queries = inner.total_queries;
            let window_ms = inner.started.elapsed().as_millis() as u64;
            let mut routes: Vec<(String, RouteBytes)> = inner
                .routes
                .iter()
                .map(|(route, rb)| (route.clone(), *rb))
                .collect();
            inner.routes.clear();
            routes.sort_by_key(|a| std::cmp::Reverse(a.1.bytes));
            let top: Vec<(String, u64, u64)> = routes
                .into_iter()
                .take(10)
                .map(|(route, rb)| (route, rb.bytes, rb.queries))
                .collect();
            inner.started = now;
            inner.total_bytes = 0;
            inner.total_queries = 0;
            (total_bytes, total_queries, window_ms, top)
        }; // lock released here
        tracing::info!(
            db_hourly_bytes = total_bytes,
            db_hourly_queries = total_queries,
            window_ms,
            top_routes = ?top,
            "hourly DB bytes by route"
        );
        true
    }

    /// Snapshot the current per-route totals without emitting (tests only).
    #[cfg(test)]
    pub fn snapshot(&self) -> BTreeMap<String, RouteBytes> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .routes
            .clone()
    }
}

static HOURLY: OnceLock<HourlyAggregator> = OnceLock::new();

/// Record one completed request's measured DB bytes for the hourly summary.
pub fn record_route_bytes(route: &str, bytes: u64, queries: u64) {
    HOURLY
        .get_or_init(HourlyAggregator::default)
        .record(route, bytes, queries);
}

/// Emit the hourly summary if the window has elapsed.
pub fn emit_hourly_if_due(now: Instant) {
    if let Some(agg) = HOURLY.get() {
        let _ = agg.emit_if_due(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn request_cost_does_not_collect_another_requests_rows() {
        let first = measure(async {
            let value = WireLength::from_sql(&Type::TEXT, "xé".as_bytes()).unwrap();
            COST.with(|cost| record(cost, value.0));
            tokio::task::yield_now().await;
            COST.with(|cost| record(cost, 0));
        });
        let second = measure(async {
            COST.with(|cost| record(cost, 17));
        });

        let (((), first), ((), second)) = tokio::join!(first, second);
        assert_eq!(first.result_bytes, 3);
        assert_eq!(first.queries, 2);
        assert_eq!(second.result_bytes, 17);
        assert_eq!(second.queries, 1);
        assert_eq!(measure(async {}).await.1, SnapshotCost::default());
    }

    #[test]
    fn hourly_aggregator_accumulates_bytes_per_route() {
        let started = Instant::now();
        let agg = HourlyAggregator::new_at(started);
        agg.record("/api/v2/issues/1", 1000, 1);
        agg.record("/api/v2/issues/1", 500, 1);
        agg.record("/api/v2/roll/dice", 2000, 1);
        let snap = agg.snapshot();
        assert_eq!(
            snap.get("/api/v2/issues/1"),
            Some(&RouteBytes {
                bytes: 1500,
                queries: 2
            })
        );
        assert_eq!(
            snap.get("/api/v2/roll/dice"),
            Some(&RouteBytes {
                bytes: 2000,
                queries: 1
            })
        );
    }

    #[test]
    fn hourly_aggregator_does_not_emit_before_the_window_elapses() {
        let started = Instant::now();
        let agg = HourlyAggregator::new_at(started);
        agg.record("/api/v2/issues/1", 1000, 1);
        assert!(!agg.emit_if_due(started + Duration::from_secs(30 * 60)));
        assert_eq!(agg.snapshot().len(), 1);
    }

    #[test]
    fn hourly_aggregator_emits_and_resets_after_the_window_elapses() {
        let started = Instant::now();
        let agg = HourlyAggregator::new_at(started);
        agg.record("/api/v2/issues/1", 1000, 1);
        agg.record("/api/v2/roll/dice", 2000, 1);
        assert!(agg.emit_if_due(started + HOURLY_WINDOW));
        assert_eq!(agg.snapshot().len(), 0);
        // A fresh window accumulates again.
        agg.record("/api/v2/issues/1", 100, 1);
        assert_eq!(agg.snapshot().len(), 1);
    }

    #[test]
    fn hourly_aggregator_reports_top_routes_by_bytes_descending() {
        let started = Instant::now();
        let agg = HourlyAggregator::new_at(started);
        agg.record("/api/v2/a", 100, 1);
        agg.record("/api/v2/b", 300, 1);
        agg.record("/api/v2/c", 200, 1);
        let top = agg.top_routes(3);
        assert_eq!(
            top,
            vec![
                ("/api/v2/b".to_string(), 300),
                ("/api/v2/c".to_string(), 200),
                ("/api/v2/a".to_string(), 100),
            ]
        );
    }
}
