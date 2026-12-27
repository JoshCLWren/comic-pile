//! Names the compact reading snapshot leaves out (#7814).
use crate::{auth::AuthenticatedUser, db, option_inputs, ApiError};
use tokio_postgres::Transaction;

/// Name the Reading Lists in a reading loop. Only this error path reads the
/// full snapshot.
pub(super) async fn graph_problem_summary(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<String, ApiError> {
    let validated = option_inputs::load_validated_contained_in_transaction(tx, user).await?;
    Ok(validated
        .graph_problem()
        .map(|problem| problem.summary())
        .unwrap_or_default())
}

/// The number of the offered issue.
pub(super) async fn issue_number(
    tx: &Transaction<'_>,
    issue_id: i32,
) -> Result<Option<String>, ApiError> {
    tx.query_opt("SELECT issue_number FROM issues WHERE id = $1", &[&issue_id])
        .await
        .map_err(db::query_error)?
        .map(|row| row.try_get(0))
        .transpose()
        .map_err(db::query_error)
}
