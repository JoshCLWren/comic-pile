//! PostgreSQL result payload cost for the shared reading-snapshot reads.
//!
//! This is deliberately a lower bound on request DB transfer, not socket,
//! TLS, or Neon billing bytes. Other statements and protocol framing do not
//! contribute. Never retain or emit SQL, parameters, or values here.

use crate::ApiError;
use std::{cell::Cell, error::Error, future::Future};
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
    /// Separate payload accumulator for bounded readers that are not the
    /// reading snapshot. `charge_row` only writes while this scope is active,
    /// so request logs and the snapshot counter are unchanged.
    static READER_BYTES: Cell<u64>;
}

/// Run one request with an isolated accumulator in the request future.
pub async fn measure<T>(request: impl Future<Output = T>) -> (T, SnapshotCost) {
    COST.scope(Cell::default(), async {
        let result = request.await;
        (result, COST.with(Cell::get))
    })
    .await
}

/// Run one bounded reader and return the binary result-payload bytes of the
/// rows charged with [`charge_row`]. Protocol framing is excluded, as for the
/// snapshot counter.
pub async fn measure_reader_bytes<T>(request: impl Future<Output = T>) -> (T, u64) {
    READER_BYTES
        .scope(Cell::new(0), async {
            let result = request.await;
            (result, READER_BYTES.with(Cell::get))
        })
        .await
}

/// Charge one returned row's binary payload to an active reader measurement.
/// Outside [`measure_reader_bytes`] this is a no-op.
pub fn charge_row(row: &Row) {
    let _ = READER_BYTES.try_with(|total| {
        let bytes = (0..row.len())
            .filter_map(|column| row.try_get::<_, Option<WireLength>>(column).ok().flatten())
            .map(|length| length.0)
            .fold(0_u64, u64::saturating_add);
        total.set(total.get().saturating_add(bytes));
    });
}

/// Charge one optional row and return it, preserving the caller's ownership.
pub(crate) fn charged_optional_row(row: Option<Row>) -> Option<Row> {
    if let Some(row) = &row {
        charge_row(row);
    }
    row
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
}
