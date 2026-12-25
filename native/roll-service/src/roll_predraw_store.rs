//! Storage for pre-drawn next rolls (one row per branch) (#7507).
//!
//! Schema/repository only: no runtime behavior changes yet. Each reader keeps at
//! most one pre-drawn offer per branch; arming a branch discards the siblings so
//! only the chosen path can be consumed.
//!
//! Schema+repo slice (#7507): functions are exercised by integration tests and
//! wired by follow-up predraw slices; not yet referenced by runtime code.
#![allow(dead_code)]

use crate::{auth::AuthenticatedUser, db, roll_offer::OfferSequence, ApiError};
use serde_json::{json, Value};

/// The four possible branches a next roll can follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PredrawBranch {
    Fresh,
    Liked,
    NotLiked,
    Snooze,
}

impl PredrawBranch {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Liked => "liked",
            Self::NotLiked => "not_liked",
            Self::Snooze => "snooze",
        }
    }

    fn parse(value: &str) -> Result<Self, ApiError> {
        match value {
            "fresh" => Ok(Self::Fresh),
            "liked" => Ok(Self::Liked),
            "not_liked" => Ok(Self::NotLiked),
            "snooze" => Ok(Self::Snooze),
            _ => Err(ApiError::Internal(
                "Invalid roll predraw branch".to_string(),
            )),
        }
    }
}

/// A stored pre-drawn roll offer for one reader/branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RollPredraw {
    pub user_id: i32,
    pub branch: PredrawBranch,
    pub source_offer: Option<i32>,
    pub pool_version: i64,
    pub die: i32,
    pub thread_id: i32,
    pub issue_id: Option<i32>,
    pub sequence: OfferSequence,
    pub armed: bool,
}

fn sequence_to_json(sequence: &OfferSequence) -> Value {
    json!({
        "face_landings": sequence.landings,
        "resolving_face": sequence.resolving_face,
        "direct_face": sequence.direct_face,
    })
}

fn sequence_from_json(value: Value) -> Result<OfferSequence, ApiError> {
    let landings = value
        .get("face_landings")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::Internal("Invalid roll predraw sequence".to_string()))?
        .iter()
        .map(|entry| {
            entry
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| ApiError::Internal("Invalid roll predraw sequence".to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let resolving_face = value
        .get("resolving_face")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| ApiError::Internal("Invalid roll predraw sequence".to_string()))?;
    let direct_face = value
        .get("direct_face")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| ApiError::Internal("Invalid roll predraw sequence".to_string()))?;
    Ok(OfferSequence {
        landings,
        resolving_face,
        direct_face,
    })
}

fn row_to_predraw(row: &tokio_postgres::Row) -> Result<RollPredraw, ApiError> {
    let branch_raw: String = row.try_get("branch").map_err(db::query_error)?;
    let sequence_text: String = row.try_get("sequence").map_err(db::query_error)?;
    let sequence_value: Value = serde_json::from_str(&sequence_text).map_err(|error| {
        tracing::error!(%error, "Invalid roll predraw sequence json");
        ApiError::Internal("Invalid roll predraw sequence".to_string())
    })?;
    Ok(RollPredraw {
        user_id: row.try_get("user_id").map_err(db::query_error)?,
        branch: PredrawBranch::parse(&branch_raw)?,
        source_offer: row.try_get("source_offer").map_err(db::query_error)?,
        pool_version: row.try_get("pool_version").map_err(db::query_error)?,
        die: row.try_get("die").map_err(db::query_error)?,
        thread_id: row.try_get("thread_id").map_err(db::query_error)?,
        issue_id: row.try_get("issue_id").map_err(db::query_error)?,
        sequence: sequence_from_json(sequence_value)?,
        armed: row.try_get("armed").map_err(db::query_error)?,
    })
}

const SELECT_COLUMNS: &str = "user_id, branch, source_offer, pool_version, die, thread_id, issue_id, sequence::text AS sequence, armed";

/// Insert or replace the pre-drawn offer for one user/branch.
pub(crate) async fn upsert(
    conn: &impl deadpool_postgres::GenericClient,
    user: AuthenticatedUser,
    predraw: &RollPredraw,
) -> Result<(), ApiError> {
    let sequence = sequence_to_json(&predraw.sequence).to_string();
    conn.execute(
        "INSERT INTO roll_predraws
            (user_id, branch, source_offer, pool_version, die, thread_id, issue_id, sequence, armed)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8::text::jsonb, $9)
         ON CONFLICT (user_id, branch) DO UPDATE SET
            source_offer = EXCLUDED.source_offer,
            pool_version = EXCLUDED.pool_version,
            die = EXCLUDED.die,
            thread_id = EXCLUDED.thread_id,
            issue_id = EXCLUDED.issue_id,
            sequence = EXCLUDED.sequence,
            armed = EXCLUDED.armed,
            created_at = now()",
        &[
            &user.id(),
            &predraw.branch.as_str(),
            &predraw.source_offer,
            &predraw.pool_version,
            &predraw.die,
            &predraw.thread_id,
            &predraw.issue_id,
            &sequence,
            &predraw.armed,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Load the pre-drawn offer for one user/branch, if present.
pub(crate) async fn get(
    conn: &impl deadpool_postgres::GenericClient,
    user: AuthenticatedUser,
    branch: PredrawBranch,
) -> Result<Option<RollPredraw>, ApiError> {
    let row = conn
        .query_opt(
            &format!(
                "SELECT {SELECT_COLUMNS} FROM roll_predraws WHERE user_id = $1 AND branch = $2"
            ),
            &[&user.id(), &branch.as_str()],
        )
        .await
        .map_err(db::query_error)?;
    row.as_ref().map(row_to_predraw).transpose()
}

/// Arm one branch and delete the sibling branches in a single statement.
///
/// Returns `true` when the named branch existed and was armed.
pub(crate) async fn arm(
    conn: &impl deadpool_postgres::GenericClient,
    user: AuthenticatedUser,
    branch: PredrawBranch,
) -> Result<bool, ApiError> {
    let row = conn
        .query_one(
            "WITH armed AS (
                UPDATE roll_predraws
                   SET armed = true
                 WHERE user_id = $1 AND branch = $2
             RETURNING 1
             ), deleted AS (
                DELETE FROM roll_predraws
                 WHERE user_id = $1 AND branch <> $2
                   AND EXISTS (SELECT 1 FROM armed)
             )
             SELECT EXISTS(SELECT 1 FROM armed) AS armed",
            &[&user.id(), &branch.as_str()],
        )
        .await
        .map_err(db::query_error)?;
    row.try_get("armed").map_err(db::query_error)
}

/// Atomically consume the armed pre-drawn offer for a user.
///
/// Returns the armed row (if any) and deletes it so it is single-use.
pub(crate) async fn take_armed(
    conn: &impl deadpool_postgres::GenericClient,
    user: AuthenticatedUser,
) -> Result<Option<RollPredraw>, ApiError> {
    let row = conn
        .query_opt(
            &format!(
                "DELETE FROM roll_predraws
                  WHERE user_id = $1 AND armed = true
                  RETURNING {SELECT_COLUMNS}"
            ),
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    row.as_ref().map(row_to_predraw).transpose()
}

/// Clear all pre-drawn offers for a user.
pub(crate) async fn clear(
    conn: &impl deadpool_postgres::GenericClient,
    user: AuthenticatedUser,
) -> Result<u64, ApiError> {
    conn.execute(
        "DELETE FROM roll_predraws WHERE user_id = $1",
        &[&user.id()],
    )
    .await
    .map_err(db::query_error)
}

#[cfg(test)]
mod tests;
