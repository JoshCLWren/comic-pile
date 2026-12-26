//! Newest Roll offer for one issue (moved out of `roll_offer.rs`, #7513).
use crate::{db, ApiError};

/// The newest Roll offer event for one issue, if any.
///
/// A Roll completion rates the issue its offer presented, so the receipt traces
/// to that offer instead of to any roll of the same series. Kept beside the
/// offer writer so the ordering rule has one home.
pub(crate) async fn latest_roll_for_issue(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    issue_id: i32,
) -> Result<Option<i32>, ApiError> {
    Ok(tx
        .query_opt(
            "SELECT id FROM events
             WHERE user_id=$1 AND type='roll' AND issue_id=$2
             ORDER BY timestamp DESC, id DESC LIMIT 1",
            &[&user_id, &issue_id],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| row.get(0)))
}
