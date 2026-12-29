//! Durable, owner-scoped dice-command writer for Roll #4405.
//!
//! This is deliberately not an HTTP route. The coordinated Roll cutover must
//! call this from authenticated Rust handlers in the SAME transaction as any
//! queue/progress/selection changes. A writer cannot independently determine
//! Reading List eligibility or validate the currently offered comic.
//!
//! Postgres user-scoped transaction locks serialize different commands; a
//! unique owner/key index guarantees retry safety even across processes.
//! Every resulting die is persisted with the action, never recomputed on replay.
use crate::{
    auth::AuthenticatedUser,
    db,
    dice_state::{self, DiceAction},
    ApiError,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_postgres::{Client, IsolationLevel, Transaction};

/// Payload is immutable for a given client-generated idempotency key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiceCommand {
    ManualSelect {
        die: i32,
    },
    Reset,
    /// The caller must prove this is the pending, Reading List-readable offer.
    Reroll {
        thread_id: i32,
    },
    /// The caller must complete issue progress in the same transaction.
    RollRating {
        thread_id: i32,
        issue_id: i32,
        rating: f64,
    },
}

/// An already committed receipt is returned unchanged after a lost response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiceMutation {
    pub event_id: i32,
    pub die_before: i32,
    pub die_after: i32,
    pub replayed: bool,
}

fn invalid(detail: &str) -> ApiError {
    ApiError::Unprocessable(detail.to_string())
}

fn typed_dice_command_value(
    kind: Option<String>,
    die: Option<i32>,
    thread_id: Option<i32>,
    issue_id: Option<i32>,
    rating: Option<f64>,
) -> Option<Value> {
    let kind = kind?;
    let mut obj = serde_json::Map::new();
    obj.insert("kind".to_string(), Value::String(kind.clone()));
    match kind.as_str() {
        "manual_select" => {
            if let Some(die) = die {
                obj.insert("die".to_string(), json!(die));
            }
        }
        "reset" => {}
        "reroll" => {
            if let Some(thread_id) = thread_id {
                obj.insert("thread_id".to_string(), json!(thread_id));
            }
        }
        "roll_rating" => {
            if let Some(thread_id) = thread_id {
                obj.insert("thread_id".to_string(), json!(thread_id));
            }
            if let Some(issue_id) = issue_id {
                obj.insert("issue_id".to_string(), json!(issue_id));
            }
            if let Some(rating) = rating {
                obj.insert("rating".to_string(), json!(rating));
            }
        }
        _ => return None,
    }
    Some(Value::Object(obj))
}

pub(crate) fn validate(key: &str, command: &DiceCommand) -> Result<(), ApiError> {
    if !(8..=128).contains(&key.len())
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(invalid("Invalid dice idempotency key"));
    }
    match command {
        DiceCommand::ManualSelect { die } => {
            dice_state::apply_action(6, DiceAction::ManualSelect(*die)).map_err(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                invalid("Invalid manual die")
            })?;
        }
        DiceCommand::Reroll { thread_id } if *thread_id <= 0 => {
            return Err(invalid("Invalid thread"));
        }
        DiceCommand::RollRating {
            thread_id,
            issue_id,
            ..
        } => {
            if *thread_id <= 0 || *issue_id <= 0 {
                return Err(invalid("Invalid issue"));
            }
            // The rating range does not depend on the reader's liked threshold.
            let action = command.action(crate::preferences::DEFAULT_LIKED_THRESHOLD);
            dice_state::apply_action(6, action).map_err(|e| {
                tracing::debug!(
                    error_kind = crate::error_kind(&e),
                    "preserved underlying error before mapping"
                );
                invalid("Invalid rating")
            })?;
        }
        _ => {}
    }
    Ok(())
}

impl DiceCommand {
    /// The pure die action. Only a rating reads `liked_threshold` (#7504).
    fn action(&self, liked_threshold: f64) -> DiceAction {
        match self {
            Self::ManualSelect { die } => DiceAction::ManualSelect(*die),
            Self::Reset => DiceAction::Reset,
            Self::Reroll { .. } => DiceAction::Reroll,
            Self::RollRating { rating, .. } => DiceAction::RollRating {
                rating: *rating,
                liked_threshold,
            },
        }
    }

    fn event_type(&self) -> &'static str {
        match self {
            Self::ManualSelect { .. } => "manual_die",
            Self::Reset => "reset_dice",
            Self::Reroll { .. } => "snooze",
            Self::RollRating { .. } => "rate",
        }
    }

    fn thread_id(&self) -> Option<i32> {
        match self {
            Self::Reroll { thread_id } | Self::RollRating { thread_id, .. } => Some(*thread_id),
            _ => None,
        }
    }

    fn issue_id(&self) -> Option<i32> {
        match self {
            Self::RollRating { issue_id, .. } => Some(*issue_id),
            _ => None,
        }
    }

    fn rating(&self) -> Option<f64> {
        match self {
            Self::RollRating { rating, .. } => Some(*rating),
            _ => None,
        }
    }
}

/// Add exactly one dice-changing event to an existing transaction.
///
/// The caller MUST commit the transaction. For Roll completion, the progress
/// update and next-offer decision must share this transaction. In particular,
/// this method must not be exposed directly as a rating or reroll HTTP action
/// without the coordinated Reading List and current-offer validation.
///
/// Lock ordering: this function takes the per-reader advisory lock as its first
/// database statement, before any row lock. A composite caller must invoke it
/// before acquiring any other row locks for the same reader (for example
/// `UPDATE issues` for progress); taking a row lock first and then calling this
/// function can deadlock against a concurrent same-reader command and surface
/// as a generic 500 (`40P01`).
pub async fn persist_in_transaction(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    idempotency_key: &str,
    command: &DiceCommand,
) -> Result<DiceMutation, ApiError> {
    validate(idempotency_key, command)?;

    // Identical to the legacy per-reader advisory key, with no session lookup.
    // The transaction holds the lock through the caller's commit or rollback.
    tx.query_one(
        "SELECT pg_advisory_xact_lock($1::bigint)",
        &[&(user.id() as i64)],
    )
    .await
    .map_err(db::query_error)?;

    if tx
        .query_opt(
            "SELECT id FROM users WHERE id = $1 FOR KEY SHARE",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?
        .is_none()
    {
        return Err(ApiError::Unauthorized(
            "Could not validate credentials".to_string(),
        ));
    }

    // A retry is checked BEFORE reading the current die. It must never step
    // the ladder twice, even when a later distinct command already occurred.
    // The typed dice_command_key column is the authoritative key (#7929).
    let previous = tx
        .query_opt(
            "SELECT id, die, die_after, context::text,
                    dice_command_kind, dice_command_die, dice_command_thread_id,
                    dice_command_issue_id, dice_command_rating
             FROM events
             WHERE user_id = $1 AND dice_command_key = $2
             LIMIT 1",
            &[&user.id(), &idempotency_key],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = previous {
        let context: String = row.get(3);
        let original: Value = serde_json::from_str(&context).map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            ApiError::Internal("Invalid event receipt".to_string())
        })?;
        let expected = serde_json::to_value(command).map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            ApiError::Internal("Invalid dice command".to_string())
        })?;
        let stored_command = typed_dice_command_value(
            row.try_get(4).map_err(db::query_error)?,
            row.try_get(5).map_err(db::query_error)?,
            row.try_get(6).map_err(db::query_error)?,
            row.try_get(7).map_err(db::query_error)?,
            row.try_get(8).map_err(db::query_error)?,
        )
        .or_else(|| original.get("dice_command").cloned());
        if stored_command.as_ref() != Some(&expected) {
            return Err(ApiError::Conflict(
                "Idempotency key already used for a different dice command".to_string(),
            ));
        }
        return Ok(DiceMutation {
            event_id: row.get(0),
            die_before: row.get(1),
            die_after: row.get(2),
            replayed: true,
        });
    }

    if let Some(thread_id) = command.thread_id() {
        if tx
            .query_opt(
                "SELECT id FROM threads WHERE id = $1 AND user_id = $2 FOR SHARE",
                &[&thread_id, &user.id()],
            )
            .await
            .map_err(db::query_error)?
            .is_none()
        {
            return Err(ApiError::NotFound("Thread not found".to_string()));
        }
    }
    if let Some(issue_id) = command.issue_id() {
        if tx
            .query_opt(
                "SELECT i.id FROM issues i
                 JOIN threads t ON t.id = i.thread_id
                 WHERE i.id = $1 AND i.thread_id = $2 AND t.user_id = $3
                   AND i.merged_into_issue_id IS NULL
                 FOR SHARE OF i, t",
                &[&issue_id, &command.thread_id(), &user.id()],
            )
            .await
            .map_err(db::query_error)?
            .is_none()
        {
            return Err(ApiError::NotFound("Issue not found".to_string()));
        }
    }

    // The reader's liked threshold is read inside this transaction and only
    // for a rating. The stored command never carries it, so a replay of the
    // same key still compares equal after the reader changes the preference.
    let liked_threshold = match command {
        DiceCommand::RollRating { .. } => {
            crate::preferences::liked_threshold(tx, user.id()).await?
        }
        _ => crate::preferences::DEFAULT_LIKED_THRESHOLD,
    };
    let before = dice_state::current_die(tx, user).await?;
    let after = dice_state::apply_action(before, command.action(liked_threshold)).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        invalid("Invalid dice command")
    })?;
    let context = json!({
        "dice_command_key": idempotency_key,
        "dice_command": command,
    })
    .to_string();
    let (dice_command_kind, dice_command_die, dice_command_thread_id, dice_command_issue_id, dice_command_rating) = match command {
        DiceCommand::ManualSelect { die } => (Some("manual_select"), Some(*die), None, None, None),
        DiceCommand::Reset => (Some("reset"), None, None, None, None),
        DiceCommand::Reroll { thread_id } => (Some("reroll"), None, Some(*thread_id), None, None),
        DiceCommand::RollRating { thread_id, issue_id, rating } => (
            Some("roll_rating"),
            None,
            Some(*thread_id),
            Some(*issue_id),
            Some(*rating),
        ),
    };
    let row = tx
        .query_one(
            "INSERT INTO events
               (user_id, type, timestamp, die, die_after, thread_id, issue_id, rating, context, dice_command_key,
                dice_command_kind, dice_command_die, dice_command_thread_id, dice_command_issue_id, dice_command_rating)
             VALUES ($1, $2, clock_timestamp(), $3, $4, $5, $6, $7, $8::text::json, $9, $10, $11, $12, $13, $14)
             RETURNING id",
            &[
                &user.id(),
                &command.event_type(),
                &before,
                &after,
                &command.thread_id(),
                &command.issue_id(),
                &command.rating(),
                &context,
                &idempotency_key,
                &dice_command_kind,
                &dice_command_die,
                &dice_command_thread_id,
                &dice_command_issue_id,
                &dice_command_rating,
            ],
        )
        .await
        .map_err(db::query_error)?;
    Ok(DiceMutation {
        event_id: row.get(0),
        die_before: before,
        die_after: after,
        replayed: false,
    })
}

/// Transaction-owning entry point for independent manual-selection and reset
/// operations. Composite Roll/rating flows must use persist_in_transaction.
pub async fn execute_standalone(
    client: &mut Client,
    user: AuthenticatedUser,
    idempotency_key: &str,
    command: &DiceCommand,
) -> Result<DiceMutation, ApiError> {
    if !matches!(
        command,
        DiceCommand::ManualSelect { .. } | DiceCommand::Reset
    ) {
        return Err(invalid("Composite dice action requires a Roll transaction"));
    }
    let tx = client
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    let result = persist_in_transaction(&tx, user, idempotency_key, command).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(result)
}

#[cfg(test)]
mod tests;
