//! Durable Roll offer writes and replay (#6791, part of #4405).
//!
//! The offer event is the single durable record of an offer. Its context keeps
//! the idempotency key, the thread this request snoozed, and the physical face
//! sequence so an exact-key retry returns the original landing sequence without
//! re-rolling or writing another event.

use crate::{auth::AuthenticatedUser, db, roll_faces::FaceDraw, ApiError};
use serde_json::{json, Value};

/// Physical landing sequence recorded with one offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfferSequence {
    /// One-based physical faces landed on, in order.
    pub landings: Vec<usize>,
    /// One-based face that resolved the offer.
    pub resolving_face: usize,
    /// One-based direct comic face of the final comic.
    pub direct_face: usize,
}

impl OfferSequence {
    /// Capture the draw that produced this offer.
    pub(crate) fn from_draw(drawn: &FaceDraw) -> Self {
        Self {
            landings: drawn.landings.clone(),
            resolving_face: drawn.resolving_face,
            direct_face: drawn.direct_face,
        }
    }

    /// Rebuild a sequence from stored event context.
    ///
    /// Events written before this slice have no sequence. Their `result` was
    /// the one-based direct pool face and the roll resolved immediately, so
    /// that value is the truthful reconstruction rather than an invented
    /// Roll Again path.
    pub(crate) fn replay(context: &Value, result: i32) -> Self {
        let direct_face =
            positive(context.get("direct_face")).unwrap_or_else(|| result.max(1) as usize);
        let resolving_face = positive(context.get("resolving_face")).unwrap_or(direct_face);
        // A present key is authoritative even when empty: one-comic Read Now
        // offers persist `face_landings: []` and must replay exactly. Only a
        // missing key (legacy events) reconstructs the direct landing.
        let landings: Vec<usize> = match context.get("face_landings").and_then(Value::as_array) {
            Some(faces) => faces.iter().filter_map(positive_value).collect(),
            None => vec![direct_face],
        };
        Self {
            landings,
            resolving_face,
            direct_face,
        }
    }

    /// Prefer typed columns; fall back to legacy JSON context.
    pub(crate) fn replay_typed_or_context(
        face_landings: Option<&[i32]>,
        resolving_face: Option<i32>,
        direct_face: Option<i32>,
        context: &Value,
        result: i32,
    ) -> Self {
        if face_landings.is_some() || resolving_face.is_some() || direct_face.is_some() {
            let direct = direct_face
                .and_then(|v| usize::try_from(v).ok())
                .filter(|v| *v > 0)
                .or_else(|| positive(context.get("direct_face")))
                .unwrap_or_else(|| result.max(1) as usize);
            let resolving = resolving_face
                .and_then(|v| usize::try_from(v).ok())
                .filter(|v| *v > 0)
                .or_else(|| positive(context.get("resolving_face")))
                .unwrap_or(direct);
            let landings = match face_landings {
                Some(faces) => faces
                    .iter()
                    .filter_map(|v| usize::try_from(*v).ok().filter(|n| *n > 0))
                    .collect(),
                None => match context.get("face_landings").and_then(Value::as_array) {
                    Some(faces) => faces.iter().filter_map(positive_value).collect(),
                    None => vec![direct],
                },
            };
            return Self {
                landings,
                resolving_face: resolving,
                direct_face: direct,
            };
        }
        Self::replay(context, result)
    }
}

fn positive(value: Option<&Value>) -> Option<usize> {
    value.and_then(positive_value)
}

fn positive_value(value: &Value) -> Option<usize> {
    value
        .as_u64()
        .filter(|value| *value > 0)
        .map(|value| value as usize)
}

/// A stored offer returned for an exact idempotency-key retry.
pub(crate) struct StoredOffer {
    pub thread_id: i32,
    pub die: i32,
    pub result: i32,
    pub issue_id: Option<i32>,
    pub issue_number: Option<String>,
    pub snoozed_thread_id: Option<i32>,
    pub sequence: OfferSequence,
}

/// Return a stored offer for an exact key retry, including the thread this
/// offer snoozed so the browser cookie can reconcile an ambiguous response.
pub(crate) async fn existing_offer(
    conn: &tokio_postgres::Client,
    user: AuthenticatedUser,
    key: &str,
) -> Result<Option<StoredOffer>, ApiError> {
    let row = conn
        .query_opt(
            "SELECT selected_thread_id,die,result,issue_id,issue_number,
                    COALESCE(snoozed_thread_id, NULLIF(context->>'snoozed_thread_id','')::int),
                    context::text, face_landings, resolving_face, direct_face
             FROM events
             WHERE user_id=$1 AND type='roll'
               AND selected_thread_id IS NOT NULL
               AND die IS NOT NULL AND result IS NOT NULL
               AND roll_offer_key=$2
             ORDER BY timestamp DESC,id DESC LIMIT 1",
            &[&user.id(), &key],
        )
        .await
        .map_err(db::query_error)?;
    match row {
        Some(row) => {
            let result: i32 = row.try_get(2).map_err(db::query_error)?;
            let context_text: String = row.try_get(6).map_err(db::query_error)?;
            let context: Value = serde_json::from_str(&context_text).map_err(|error| {
                tracing::error!(%error, "Invalid stored Roll offer context");
                ApiError::Internal("Roll offer unavailable".to_string())
            })?;
            let face_landings: Option<Vec<i32>> = row.try_get(7).map_err(db::query_error)?;
            let resolving_face: Option<i32> = row.try_get(8).map_err(db::query_error)?;
            let direct_face: Option<i32> = row.try_get(9).map_err(db::query_error)?;
            Ok(Some(StoredOffer {
                thread_id: row.try_get(0).map_err(db::query_error)?,
                die: row.try_get(1).map_err(db::query_error)?,
                result,
                issue_id: row.try_get(3).map_err(db::query_error)?,
                issue_number: row.try_get(4).map_err(db::query_error)?,
                snoozed_thread_id: row.try_get(5).map_err(db::query_error)?,
                sequence: OfferSequence::replay_typed_or_context(
                    face_landings.as_deref(),
                    resolving_face,
                    direct_face,
                    &context,
                    result,
                ),
            }))
        }
        None => Ok(None),
    }
}

/// The driver binds `context` as a String. `$7::text::json` keeps the wire
/// type text and casts to JSON server-side; a direct JSON cast rejected it.
///
/// #3230: events are keyed by operation/identity, never by reading session.
/// The offer event alone carries the pending offer for every reader; session
/// storage was dropped in #5886. Typed columns carry the remaining context
/// keys (#8275); context is retained for rollout compatibility.
pub(crate) const OFFER_EVENT_INSERT: &str = "INSERT INTO events
   (type,user_id,selected_thread_id,die,result,issue_id,
    issue_number,selection_method,context,timestamp,roll_offer_key,
    snoozed_thread_id,face_landings,resolving_face,direct_face)
 VALUES ('roll',$1,$2,$3,$4,$5,$6,'rust_uniform',$7::text::json,NOW(),$8,$9,$10,$11,$12)
 RETURNING id";

pub(crate) struct OfferWrite<'a> {
    pub thread_id: i32,
    pub issue_id: i32,
    pub issue_number: Option<String>,
    pub die: i32,
    pub result: i32,
    pub idempotency_key: &'a str,
    pub snoozed_thread_id: Option<i32>,
    pub sequence: &'a OfferSequence,
}

/// Write the roll offer event. The event is the single durable record of the
/// offer and of the pending selection it creates (#3230). Extracted so the
/// real write path can be exercised against disposable Postgres.
pub(crate) async fn persist_offer(
    tx: &tokio_postgres::Transaction<'_>,
    user: AuthenticatedUser,
    write: OfferWrite<'_>,
) -> Result<i32, ApiError> {
    let context = json!({
        "roll_offer_key": write.idempotency_key,
        "snoozed_thread_id": write.snoozed_thread_id,
        "face_landings": write.sequence.landings,
        "resolving_face": write.sequence.resolving_face,
        "direct_face": write.sequence.direct_face,
    });
    let face_landings: Vec<i32> = write
        .sequence
        .landings
        .iter()
        .map(|v| i32::try_from(*v).unwrap_or(i32::MAX))
        .collect();
    let resolving_face = i32::try_from(write.sequence.resolving_face).unwrap_or(i32::MAX);
    let direct_face = i32::try_from(write.sequence.direct_face).unwrap_or(i32::MAX);
    let row = tx
        .query_one(
            OFFER_EVENT_INSERT,
            &[
                &user.id(),
                &write.thread_id,
                &write.die,
                &write.result,
                &write.issue_id,
                &write.issue_number,
                &context.to_string(),
                &write.idempotency_key,
                &write.snoozed_thread_id,
                &face_landings,
                &resolving_face,
                &direct_face,
            ],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.get(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_reads_the_recorded_sequence() {
        let context = json!({
            "face_landings": [4, 3, 1],
            "resolving_face": 1,
            "direct_face": 1
        });
        let sequence = OfferSequence::replay(&context, 2);
        assert_eq!(sequence.landings, vec![4, 3, 1]);
        assert_eq!(sequence.resolving_face, 1);
        assert_eq!(sequence.direct_face, 1);
    }

    #[test]
    fn replay_preserves_the_empty_landings_of_a_one_comic_read_now() {
        let context = json!({
            "face_landings": [],
            "resolving_face": 1,
            "direct_face": 1
        });
        let sequence = OfferSequence::replay(&context, 1);
        assert!(sequence.landings.is_empty());
        assert_eq!(sequence.resolving_face, 1);
        assert_eq!(sequence.direct_face, 1);
    }

    #[test]
    fn replay_reconstructs_legacy_events_from_result() {
        let context = json!({"roll_offer_key": "legacy"});
        let sequence = OfferSequence::replay(&context, 3);
        assert_eq!(sequence.landings, vec![3]);
        assert_eq!(sequence.resolving_face, 3);
        assert_eq!(sequence.direct_face, 3);
    }

    #[test]
    fn replay_ignores_malformed_stored_faces() {
        let context = json!({
            "face_landings": [0, "x", 2],
            "resolving_face": 0,
            "direct_face": null
        });
        let sequence = OfferSequence::replay(&context, 5);
        assert_eq!(sequence.landings, vec![2]);
        assert_eq!(sequence.resolving_face, 5);
        assert_eq!(sequence.direct_face, 5);
    }

    #[test]
    fn replay_prefers_typed_columns() {
        let context = json!({"face_landings": [9], "resolving_face": 9, "direct_face": 9});
        let sequence = OfferSequence::replay_typed_or_context(
            Some(&[4, 3, 1]),
            Some(1),
            Some(1),
            &context,
            2,
        );
        assert_eq!(sequence.landings, vec![4, 3, 1]);
        assert_eq!(sequence.resolving_face, 1);
        assert_eq!(sequence.direct_face, 1);
    }

    #[test]
    fn replay_typed_empty_landings_stays_empty() {
        let context = json!({"face_landings": [9]});
        let sequence = OfferSequence::replay_typed_or_context(Some(&[]), Some(1), Some(1), &context, 1);
        assert!(sequence.landings.is_empty());
        assert_eq!(sequence.resolving_face, 1);
        assert_eq!(sequence.direct_face, 1);
    }
}
