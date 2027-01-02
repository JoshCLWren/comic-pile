//! Response projection for a recorded or restored Roll offer.

use super::{result_view, OfferSequence, RollOfferResponse};
use crate::{auth::AuthenticatedUser, db, ApiError};

pub(super) struct OfferMetadata {
    pub(super) thread_id: i32,
    pub(super) title: String,
    pub(super) issues_remaining: i32,
    pub(super) queue_position: i32,
    pub(super) total_issues: Option<i32>,
    pub(super) reading_progress: Option<String>,
    pub(super) next_unread_issue_id: Option<i32>,
    pub(super) next_unread_issue_number: Option<String>,
}

/// Load the retained thread projection only. Issue identity always comes from
/// the live evaluated frontier, never from the denormalized stored pointer.
pub(super) async fn offer_metadata(
    conn: &tokio_postgres::Client,
    user: AuthenticatedUser,
    thread_id: i32,
    candidates: Vec<i32>,
) -> Result<OfferMetadata, ApiError> {
    // The pending Roll view must show the same canonical display position as
    // the Queue list and Thread Detail, not the raw stored `queue_position`.
    let position = crate::threads::display_position_expr("$2", "$1", "$3");
    let sql = format!(
        "SELECT t.id,t.title,t.issues_remaining,t.queue_position,
                t.total_issues,t.reading_progress,
                {position} AS computed_position,
                t.next_unread_issue_id,
                i.issue_number
          FROM threads t
          LEFT JOIN issues i ON i.id = t.next_unread_issue_id AND i.thread_id = t.id
          WHERE t.id=$1 AND t.user_id=$2",
    );
    let row = conn
        .query_opt(&sql, &[&thread_id, &user.id(), &candidates])
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::Internal("Roll offer unavailable".to_string()))?;
    // SQL NULL means the thread is outside the active queue; fall back to the
    // stored value instead of panicking on a NULL -> i32 read.
    let computed_position: Option<i32> = row.try_get(6).map_err(db::query_error)?;
    let stored_position: i32 = row.try_get(3).map_err(db::query_error)?;
    Ok(OfferMetadata {
        thread_id: row.try_get(0).map_err(db::query_error)?,
        title: row.try_get(1).map_err(db::query_error)?,
        issues_remaining: row.try_get(2).map_err(db::query_error)?,
        queue_position: computed_position.unwrap_or(stored_position),
        total_issues: row.try_get(4).map_err(db::query_error)?,
        reading_progress: row.try_get(5).map_err(db::query_error)?,
        next_unread_issue_id: row.try_get(7).map_err(db::query_error)?,
        next_unread_issue_number: row.try_get(8).map_err(db::query_error)?,
    })
}

/// Load the thread projection and the result view on one connection.
///
/// Both reads are sent together, so tokio-postgres pipelines them and the
/// result view adds no network round trip to the offer.
pub(super) async fn offer_display(
    conn: &tokio_postgres::Client,
    user: AuthenticatedUser,
    thread_id: i32,
    candidates: Vec<i32>,
    issue_id: Option<i32>,
) -> Result<OfferDisplay, ApiError> {
    // The offer never sets `explanation`, so the view's reason matches it.
    let explanation: Option<String> = None;
    let (metadata, view) = tokio::try_join!(
        offer_metadata(conn, user, thread_id, candidates),
        result_view::load(conn, user, issue_id, explanation),
    )?;
    Ok(OfferDisplay { metadata, view })
}

/// Thread projection plus the offered comic's result view.
pub(super) struct OfferDisplay {
    metadata: OfferMetadata,
    view: Option<result_view::RollResultView>,
}

pub(super) fn response(
    display: OfferDisplay,
    issue_id: Option<i32>,
    issue_number: Option<String>,
    die: i32,
    result: i32,
    snoozed_thread_id: Option<i32>,
    sequence: &OfferSequence,
) -> RollOfferResponse {
    let OfferDisplay {
        metadata,
        view: result_view,
    } = display;
    RollOfferResponse {
        thread_id: metadata.thread_id,
        title: metadata.title,
        issues_remaining: metadata.issues_remaining,
        queue_position: metadata.queue_position,
        die_size: die,
        result,
        face_landings: sequence.landings.clone(),
        resolving_face: sequence.resolving_face,
        direct_face: sequence.direct_face,
        offset: 0,
        snoozed_count: i32::from(snoozed_thread_id.is_some()),
        next_issue_id: issue_id,
        next_issue_number: issue_number.clone(),
        issue_id,
        issue_number,
        total_issues: metadata.total_issues,
        reading_progress: metadata.reading_progress,
        explanation: None,
        last_rolled_result: Some(result),
        snoozed_thread_id,
        snoozed_thread_ids: None,
        result_view,
        write_through: Default::default(),
    }
}
