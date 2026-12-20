//! The special faces switch for the eligible face plan read (#7528).

use crate::{db, ApiError, AppState};

/// Whether the reader turned special faces on. A reader with no preference row
/// has them off. The read runs under the request budget, like the ranking reads.
pub(super) async fn enabled(state: &AppState, user_id: i32) -> Result<bool, ApiError> {
    let connection = db::checkout(state).await?;
    let row = db::query_one_optional(
        state,
        connection,
        crate::preferences::SPECIAL_FACES_SELECT,
        &[&user_id],
    )
    .await?;
    Ok(row.is_some_and(|r| r.get(0)))
}
