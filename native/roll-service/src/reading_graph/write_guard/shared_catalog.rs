//! Guard shared provider issue metadata consumed by multiple personal graphs.

use super::validate_transition;
use crate::{auth::AuthenticatedUser, db, option_inputs, queue, ApiError};
use std::collections::BTreeSet;
use tokio_postgres::Transaction;

const READERS_CHANGED: &str =
    "The readers affected by this catalog update changed. Nothing was changed; retry the update.";
const OTHER_READER_CONFLICT: &str =
    "This catalog update would leave another reading graph unsafe. Nothing was changed.";

/// Whether a validate error is the guard refusing the change on purpose
/// (#8012). A changed reader set is a race worth retrying, and database or
/// internal failures are not refusals, so only those stay retryable.
pub(crate) fn is_deliberate_refusal(error: &ApiError) -> bool {
    matches!(error, ApiError::Conflict(detail) if detail != READERS_CHANGED)
}

pub(crate) struct SharedIssueReaders<'a> {
    actor: AuthenticatedUser,
    provider: &'a str,
    external_ids: &'a [String],
    locked: BTreeSet<i32>,
}

pub(crate) type Snapshots = Vec<(AuthenticatedUser, option_inputs::OptionInputs)>;

impl<'a> SharedIssueReaders<'a> {
    /// Acquire every reader lock in a single order, before taking identity
    /// row locks. Include the actor even when these are new references.
    pub(crate) async fn lock(
        tx: &Transaction<'_>,
        actor: AuthenticatedUser,
        provider: &'a str,
        external_ids: &'a [String],
    ) -> Result<Self, ApiError> {
        let mut scope = Self {
            actor,
            provider,
            external_ids,
            locked: BTreeSet::from([actor.id()]),
        };
        let readers = scope.readers(tx).await?;
        scope.locked.extend(readers);
        for &id in &scope.locked {
            queue::lock_queue(tx, id).await?;
        }
        Ok(scope)
    }

    /// Include non-confirmed mappings too: promoting an existing mapping
    /// does not necessarily acquire a fresh foreign-key lock on its identity.
    async fn readers(&self, tx: &Transaction<'_>) -> Result<Vec<i32>, ApiError> {
        Ok(tx
            .query(
                "SELECT DISTINCT t.user_id
                 FROM external_identities e
                 JOIN issue_external_identity_mappings m ON m.external_identity_id = e.id
                 JOIN issues i ON i.id = m.issue_id
                 JOIN threads t ON t.id = i.thread_id
                 WHERE e.provider = $1 AND e.entity_type = 'issue'
                   AND e.external_id = ANY($2::text[]) AND t.user_id IS NOT NULL",
                &[&self.provider, &self.external_ids],
            )
            .await
            .map_err(db::query_error)?
            .into_iter()
            .map(|row| row.get(0))
            .collect())
    }

    async fn verify_readers(&self, tx: &Transaction<'_>) -> Result<(), ApiError> {
        if self
            .readers(tx)
            .await?
            .iter()
            .any(|id| !self.locked.contains(id))
        {
            return Err(ApiError::Conflict(READERS_CHANGED.into()));
        }
        Ok(())
    }

    fn redact(&self, reader: AuthenticatedUser, error: ApiError) -> ApiError {
        if reader.id() == self.actor.id() || error.is_database_unavailable() {
            return error;
        }
        // A failure that is not a graph decision must not turn into a refusal
        // (#8012): the catch-up would defer a retryable failure for 30 days.
        // Its detail can name another reader, so only the kind is kept.
        match error {
            ApiError::DeadlockDetected | ApiError::RequestTimeout => error,
            ApiError::Internal(_) => ApiError::Internal("Internal Server Error".into()),
            ApiError::ServiceUnavailable(_) => {
                ApiError::ServiceUnavailable("Service Unavailable".into())
            }
            _ => ApiError::Conflict(OTHER_READER_CONFLICT.into()),
        }
    }

    /// Call after locking existing target identity rows and before changing
    /// graph evidence. Do not try to take a newly discovered reader lock
    /// while holding identity rows: that would invert the writer lock order.
    pub(crate) async fn snapshot(
        &self,
        tx: &Transaction<'_>,
        mut actor_before: Option<option_inputs::OptionInputs>,
    ) -> Result<Snapshots, ApiError> {
        self.verify_readers(tx).await?;
        let mut snapshots = Vec::with_capacity(self.locked.len());
        for &id in &self.locked {
            let reader = AuthenticatedUser::from_id(id);
            let before = if id == self.actor.id() {
                actor_before.take()
            } else {
                None
            };
            let inputs = match before {
                Some(inputs) => inputs,
                None => option_inputs::load_inputs_in_transaction(tx, reader)
                    .await
                    .map_err(|error| self.redact(reader, error))?,
            };
            snapshots.push((reader, inputs));
        }
        Ok(snapshots)
    }

    pub(crate) async fn validate(
        &self,
        tx: &Transaction<'_>,
        before: Snapshots,
    ) -> Result<(), ApiError> {
        // A parallel insert can win an upsert for a previously absent key.
        // Lock the final identity rows exclusively (blocking new FK links),
        // then reject any newly visible owner rather than validating unlocked.
        tx.query(
            "SELECT id FROM external_identities
             WHERE provider = $1 AND entity_type = 'issue'
               AND external_id = ANY($2::text[])
             ORDER BY external_id FOR UPDATE",
            &[&self.provider, &self.external_ids],
        )
        .await
        .map_err(db::query_error)?;
        self.verify_readers(tx).await?;
        for (reader, inputs) in before {
            validate_transition(tx, reader, Some(inputs))
                .await
                .map_err(|error| self.redact(reader, error))?;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod test_fixtures;

#[cfg(test)]
mod refusal_tests {
    use super::*;

    /// #8012: only the guard's own refusal is final. A reader-set race and a
    /// database or internal failure stay retryable.
    #[test]
    fn only_a_guard_conflict_counts_as_a_deliberate_refusal() {
        assert!(is_deliberate_refusal(&ApiError::Conflict(
            OTHER_READER_CONFLICT.into()
        )));
        assert!(is_deliberate_refusal(&ApiError::Conflict(
            "This change would create a reading-order cycle.".into()
        )));
        assert!(!is_deliberate_refusal(&ApiError::Conflict(
            READERS_CHANGED.into()
        )));
        assert!(!is_deliberate_refusal(&ApiError::database_unavailable()));
        assert!(!is_deliberate_refusal(&ApiError::Internal(
            "Internal Server Error".into()
        )));
        assert!(!is_deliberate_refusal(&ApiError::DeadlockDetected));
    }

    /// #8012: another reader's internal failure keeps its kind but loses its
    /// detail, so it is neither leaked nor mistaken for a refusal.
    #[test]
    fn another_readers_internal_failure_is_not_redacted_into_a_refusal() {
        let readers = SharedIssueReaders {
            actor: AuthenticatedUser::for_test(1),
            provider: "comicvine",
            external_ids: &[],
            locked: BTreeSet::new(),
        };
        let other = AuthenticatedUser::for_test(2);
        let internal = readers.redact(other, ApiError::Internal("reader 2 secret".into()));
        assert!(matches!(&internal, ApiError::Internal(d) if d == "Internal Server Error"));
        assert!(!is_deliberate_refusal(&internal));
        let deadlock = readers.redact(other, ApiError::DeadlockDetected);
        assert!(!is_deliberate_refusal(&deadlock));
        let refusal = readers.redact(other, ApiError::BadRequest("cycle for reader 2".into()));
        assert!(matches!(&refusal, ApiError::Conflict(d) if d == OTHER_READER_CONFLICT));
        assert!(is_deliberate_refusal(&refusal));
    }
}
