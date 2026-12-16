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
                    NULLIF(context->>'snoozed_thread_id','')::int,context::text
             FROM events
             WHERE user_id=$1 AND type='roll'
               AND selected_thread_id IS NOT NULL
               AND die IS NOT NULL AND result IS NOT NULL
               AND context->>'roll_offer_key'=$2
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
            Ok(Some(StoredOffer {
                thread_id: row.try_get(0).map_err(db::query_error)?,
                die: row.try_get(1).map_err(db::query_error)?,
                result,
                issue_id: row.try_get(3).map_err(db::query_error)?,
                issue_number: row.try_get(4).map_err(db::query_error)?,
                snoozed_thread_id: row.try_get(5).map_err(db::query_error)?,
                sequence: OfferSequence::replay(&context, result),
            }))
        }
        None => Ok(None),
    }
}

/// Text-first cast: the driver binds `context` as text, so `$7::json` makes
/// PostgreSQL infer a JSON parameter and reject the String. `::text::json`
/// keeps the wire type text and performs the cast server-side.
///
/// #3230: events are keyed by operation/identity, never by reading session.
/// `session_id` is no longer stamped on roll-offer events; the legacy pending
/// bridge still updates the sessions table separately when a row exists.
pub(crate) const OFFER_EVENT_INSERT: &str = "INSERT INTO events
   (type,user_id,selected_thread_id,die,result,issue_id,
    issue_number,selection_method,context,timestamp)
 VALUES ('roll',$1,$2,$3,$4,$5,$6,'rust_uniform',$7::text::json,NOW())
 RETURNING id";

/// Keep only faces still eligible under a fresh Reading List evaluation.
///
/// The first Reading List snapshot is taken before the per-reader write lock,
/// so a concurrent writer can change the queue, a prerequisite or reading
/// order, or blocked state between that snapshot and the lock while a thread
/// stays `active`. Status alone cannot see those changes, so this re-runs the
/// canonical evaluator over one owner-scoped snapshot statement inside the
/// locked transaction and keeps only exact `(thread, issue)` pairs it still
/// fronts. That is the whole eligibility invariant, not a second SQL copy of
/// part of it.
pub(crate) async fn reconcile_pool(
    tx: &tokio_postgres::Transaction<'_>,
    user: AuthenticatedUser,
    pool: Vec<crate::reading_constraints::EligibleFrontier>,
) -> Result<Vec<crate::reading_constraints::EligibleFrontier>, ApiError> {
    if pool.is_empty() {
        return Ok(pool);
    }
    let validated = crate::option_inputs::load_validated_contained_in_transaction(tx, user).await?;
    let fresh = validated.eligible_frontiers().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Invalid reading constraints".to_string())
    })?;
    let still_eligible: std::collections::HashSet<(i32, i32)> = fresh
        .into_iter()
        .map(|frontier| (frontier.thread_id, frontier.issue_id))
        .collect();
    Ok(pool
        .into_iter()
        .filter(|frontier| still_eligible.contains(&(frontier.thread_id, frontier.issue_id)))
        .collect())
}

pub(crate) struct OfferWrite<'a> {
    /// Live session row for the legacy pending bridge, when one exists.
    /// Sessionless offers stamp `NULL` and skip the bridge (#4350); the
    /// offer event alone carries the pending state event-derived readers use.
    pub session_id: Option<i32>,
    pub thread_id: i32,
    pub issue_id: i32,
    pub issue_number: Option<String>,
    pub die: i32,
    pub result: i32,
    pub idempotency_key: &'a str,
    pub snoozed_thread_id: Option<i32>,
    pub sequence: &'a OfferSequence,
}

/// Write the roll event and advance the retained pending bridge atomically.
/// Extracted so the real write path can be exercised against disposable Postgres.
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
            ],
        )
        .await
        .map_err(db::query_error)?;
    // The legacy rating bridge reads both pending columns. Advance it only
    // when a session row already exists (#4350): leaving the issue unset
    // would make the next bootstrap fail its pending validation, while
    // sessionless readers derive pending from the event written above.
    if let Some(session_id) = write.session_id {
        let updated = tx
            .execute(
                "UPDATE sessions
                 SET pending_thread_id=$1,pending_issue_id=$2,
                     pending_thread_updated_at=NOW()
                 WHERE id=$3 AND user_id=$4",
                &[&write.thread_id, &write.issue_id, &session_id, &user.id()],
            )
            .await
            .map_err(db::query_error)?;
        if updated != 1 {
            return Err(ApiError::Conflict(
                "Reading session changed; try again".to_string(),
            ));
        }
    }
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

    fn frontier(thread_id: i32) -> crate::reading_constraints::EligibleFrontier {
        crate::reading_constraints::EligibleFrontier {
            thread_id,
            issue_id: thread_id * 100,
            queue_position: thread_id,
        }
    }

    async fn seeded(
        url: &str,
        statements: &str,
    ) -> (tokio_postgres::Client, tokio::sync::MutexGuard<'static, ()>) {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let guard = crate::test_support::reset_for_test(&state).await;
        let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute(statements)
            .await
            .expect("seed canonical schema");
        (client, guard)
    }

    #[tokio::test]
    async fn reconcile_pool_drops_threads_that_left_the_owner_queue() {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let (mut client, _db) = seeded(
            &url,
            r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (10, 1, 'First', 1, 'active', 1),
                        (11, 1, 'Second', 1, 'active', 2);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (1000, 10, '1', 'unread', now(), 1),
                        (1100, 11, '1', 'unread', now(), 1);
                 UPDATE threads SET next_unread_issue_id=1000 WHERE id=10;
                 UPDATE threads SET next_unread_issue_id=1100 WHERE id=11;"#,
        )
        .await;
        let user = AuthenticatedUser::for_test(1);
        let tx = client.transaction().await.unwrap();
        let pool = vec![frontier(10), frontier(11)];
        let kept = reconcile_pool(&tx, user, pool.clone()).await.unwrap();
        assert_eq!(
            kept.iter().map(|face| face.thread_id).collect::<Vec<_>>(),
            vec![10, 11]
        );
        // A prerequisite recorded after the caller's snapshot blocks the
        // second series while its thread stays active: status alone would
        // keep offering it, the fresh evaluator must not.
        tx.execute(
            "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, note, origin)
             VALUES (NOW(), 1000, 1100, '', 'reader')",
            &[],
        )
        .await
        .unwrap();
        let kept = reconcile_pool(&tx, user, pool.clone()).await.unwrap();
        assert_eq!(
            kept.iter().map(|face| face.thread_id).collect::<Vec<_>>(),
            vec![10],
            "a newly blocked frontier is reconciled while still active"
        );
        tx.execute(
            "DELETE FROM dependencies WHERE source_issue_id=1000 AND target_issue_id=1100",
            &[],
        )
        .await
        .unwrap();
        let kept = reconcile_pool(&tx, user, pool.clone()).await.unwrap();
        assert_eq!(
            kept.iter().map(|face| face.thread_id).collect::<Vec<_>>(),
            vec![10, 11]
        );
        tx.execute("UPDATE threads SET status='completed' WHERE id=11", &[])
            .await
            .unwrap();
        let kept = reconcile_pool(&tx, user, pool).await.unwrap();
        assert_eq!(
            kept.iter().map(|face| face.thread_id).collect::<Vec<_>>(),
            vec![10],
            "stale composition is reconciled"
        );
        let other = AuthenticatedUser::for_test(2);
        assert!(reconcile_pool(&tx, other, vec![frontier(10)])
            .await
            .unwrap()
            .is_empty());
        let _ = tx.rollback().await;
    }
}
