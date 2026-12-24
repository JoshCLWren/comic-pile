//! Pre-drawn roll storage: one row per reader per roll branch (#7507, part 1/4).
//!
//! Everything the next roll needs is known before the reader clicks. Each
//! possible next-branch (`fresh`, `liked`, `not_liked`, `snooze`) is drawn
//! ahead of time and stored here so a click is a cheap commit instead of a
//! full draw. The draw itself is pure and in memory (`draw_offer`); the time
//! goes into loading its inputs, which is what pre-draw removes from the click
//! path.
//!
//! This slice is schema + repository only: no route or behavior change, and
//! no caller yet. Later slices in #7500 wire these rows into the offer path.

use crate::{db, ApiError};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio_postgres::GenericClient;

/// One pre-drawn roll branch for one reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PredrawRow {
    pub user_id: i64,
    pub branch: String,
    /// The offer/event this branch follows; `None` for `fresh`.
    pub source_offer: Option<i64>,
    /// From `roll_pool_version()` at draw time.
    pub pool_version: i64,
    pub die: i32,
    pub thread_id: i32,
    pub issue_id: Option<i32>,
    pub sequence: SequenceJson,
    pub armed: bool,
    pub created_at: Option<DateTime<Utc>>,
}

/// Serialized `OfferSequence` stored in the `jsonb` column.
///
/// Field names are the wire contract with `roll_offer`'s event context:
/// `face_landings`, `resolving_face`, `direct_face`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SequenceJson {
    pub face_landings: Vec<i32>,
    pub resolving_face: i32,
    pub direct_face: i32,
}

/// Everything a caller needs to pre-draw one branch row, grouped so
/// `upsert` keeps its argument count bounded.
#[derive(Debug, Clone)]
pub(crate) struct PredrawInput {
    /// The offer/event this branch follows; `None` for `fresh`.
    pub source_offer: Option<i64>,
    /// From `roll_pool_version()` at draw time.
    pub pool_version: i64,
    pub die: i32,
    pub thread_id: i32,
    pub issue_id: Option<i32>,
    pub sequence: SequenceJson,
}

const PREDRAW_COLUMNS: &str =
    "user_id, branch, source_offer, pool_version, die, thread_id, issue_id, sequence, armed, created_at";

/// Deserialize a row from the predraw table.
fn row_to_predraw(row: &tokio_postgres::Row) -> Result<PredrawRow, ApiError> {
    let sequence: serde_json::Value = row.try_get(7).map_err(db::query_error)?;
    let sequence = serde_json::from_value(sequence)
        .map_err(|error| ApiError::Internal(format!("roll predraw sequence JSON invalid: {error}")))?;
    Ok(PredrawRow {
        user_id: row.try_get(0).map_err(db::query_error)?,
        branch: row.try_get(1).map_err(db::query_error)?,
        source_offer: row.try_get(2).map_err(db::query_error)?,
        pool_version: row.try_get(3).map_err(db::query_error)?,
        die: row.try_get(4).map_err(db::query_error)?,
        thread_id: row.try_get(5).map_err(db::query_error)?,
        issue_id: row.try_get(6).map_err(db::query_error)?,
        sequence,
        armed: row.try_get(8).map_err(db::query_error)?,
        created_at: row.try_get(9).map_err(db::query_error)?,
    })
}

/// Upsert one pre-drawn branch row for one reader.
///
/// The `(user_id, branch)` primary key is the conflict target, so a newer
/// pre-draw for the same branch replaces an older one atomically. New rows
/// start un-armed; use [`arm`] to select the branch the reader's next click
/// will take.
#[allow(dead_code)]
pub(crate) async fn upsert<C: GenericClient>(
    client: &C,
    user_id: i64,
    branch: &str,
    input: PredrawInput,
) -> Result<PredrawRow, ApiError> {
    let sequence_json = serde_json::to_value(&input.sequence)
        .map_err(|error| ApiError::Internal(format!("roll predraw sequence serialize failed: {error}")))?;
    let row = client
        .query_one(
            &format!(
                "INSERT INTO roll_predraws ({PREDRAW_COLUMNS}) \
                 VALUES ($1::bigint, $2::text, $3::bigint, $4::bigint, $5::int, $6::int, $7::int, $8::jsonb, $9::boolean, now()) \
                 ON CONFLICT (user_id, branch) DO UPDATE SET \
                     source_offer = EXCLUDED.source_offer, \
                     pool_version = EXCLUDED.pool_version, \
                     die = EXCLUDED.die, \
                     thread_id = EXCLUDED.thread_id, \
                     issue_id = EXCLUDED.issue_id, \
                     sequence = EXCLUDED.sequence, \
                     armed = EXCLUDED.armed, \
                     created_at = now() \
                 RETURNING {PREDRAW_COLUMNS}"
            ),
            &[
                &user_id,
                &branch,
                &input.source_offer,
                &input.pool_version,
                &input.die,
                &input.thread_id,
                &input.issue_id,
                &sequence_json,
                &false,
            ],
        )
        .await
        .map_err(db::query_error)?;
    row_to_predraw(&row)
}

/// Get one pre-drawn branch row for one reader, when it exists.
#[allow(dead_code)]
pub(crate) async fn get<C: GenericClient>(
    client: &C,
    user_id: i64,
    branch: &str,
) -> Result<Option<PredrawRow>, ApiError> {
    let row = client
        .query_opt(
            &format!(
                "SELECT {PREDRAW_COLUMNS} FROM roll_predraws \
                 WHERE user_id = $1::bigint AND branch = $2::text"
            ),
            &[&user_id, &branch],
        )
        .await
        .map_err(db::query_error)?;
    row.map(|row| row_to_predraw(&row)).transpose()
}

/// Arm one branch for one reader: set `armed` on it and delete the sibling
/// branches, both in one statement so the reader has exactly one armed row
/// at a time.
///
/// Sibling branches are deleted because their `source_offer` is no longer
/// reachable once one branch is taken. The data-modifying CTE makes this
/// atomic: both the update and the delete commit together, or neither does.
#[allow(dead_code)]
pub(crate) async fn arm<C: GenericClient>(
    client: &C,
    user_id: i64,
    branch: &str,
) -> Result<(), ApiError> {
    client
        .execute(
            "WITH armed AS ( \
                 UPDATE roll_predraws SET armed = true \
                 WHERE user_id = $1::bigint AND branch = $2::text \
                 RETURNING user_id, branch \
             ) \
             DELETE FROM roll_predraws \
             WHERE user_id = $1::bigint AND branch <> $2::text",
            &[&user_id, &branch],
        )
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// Take (delete and return) the armed row for one reader.
///
/// Single-use: two concurrent callers cannot both take the row. PostgreSQL
/// row locks serialize the `DELETE ... RETURNING`, so exactly one caller sees
/// the row and the other sees `None`.
#[allow(dead_code)]
pub(crate) async fn take_armed<C: GenericClient>(
    client: &C,
    user_id: i64,
) -> Result<Option<PredrawRow>, ApiError> {
    rows_into_first(
        client,
        &format!(
            "DELETE FROM roll_predraws \
             WHERE user_id = $1::bigint AND armed \
             RETURNING {PREDRAW_COLUMNS}"
        ),
        &[&user_id],
    )
    .await
}

/// Clear (delete) every pre-drawn branch for one reader.
#[allow(dead_code)]
pub(crate) async fn clear<C: GenericClient>(
    client: &C,
    user_id: i64,
) -> Result<(), ApiError> {
    client
        .execute(
            "DELETE FROM roll_predraws WHERE user_id = $1::bigint",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// Take the first row from a `DELETE ... RETURNING` result. Returns `None`
/// when no row was taken; PostgreSQL row locking makes this single-use.
async fn rows_into_first<C: GenericClient>(
    client: &C,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> Result<Option<PredrawRow>, ApiError> {
    let rows = client.query(sql, params).await.map_err(db::query_error)?;
    rows.into_iter()
        .next()
        .map(|row| row_to_predraw(&row))
        .transpose()
}

#[cfg(test)]
mod tests;
