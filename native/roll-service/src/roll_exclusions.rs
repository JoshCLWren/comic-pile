//! Durable thread exclusions the roll pool applies on every reader path:
//! reader-owned "Remove from Queue" exclusions. Temporary snoozes are
//! browser-owned; the legacy cross-session Fibonacci snooze backoff was removed
//! (#6029) because the Roll offer no longer applies it.
use crate::{db, ApiError};
use tokio_postgres::Transaction;

/// Reader-owned durable queue exclusions (`fetch_excluded_thread_ids`).
/// Durable "Remove from Queue" exclusions, reader-owned rather than
/// session-owned: the series stays out of the roll pool across sessions until
/// it is explicitly restored (#3807).
pub(crate) async fn excluded_status_ids(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<Vec<i32>, ApiError> {
    Ok(tx
        .query(
            "SELECT id FROM threads WHERE user_id = $1 AND status = 'excluded' ORDER BY id",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| row.get(0))
        .collect())
}
