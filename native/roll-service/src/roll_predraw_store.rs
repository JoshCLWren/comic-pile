//! Storage for pre-drawn next rolls: one row per reader branch (#7507).
//!
//! Schema and repository only. No behavior change: callers decide when to
//! upsert, arm or take a pre-drawn row.

#![forbid(unsafe_code)]

use crate::{db, ApiError, AppState};
use serde_json::Value;

/// Abstracts the small set of database operations this store needs so it works
/// with both a checked-out pool connection and a transaction.
pub trait RollPredrawClient {
    async fn predraw_execute(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<u64, ApiError>;

    async fn predraw_query_opt(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Option<tokio_postgres::Row>, ApiError>;

    async fn predraw_query(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Vec<tokio_postgres::Row>, ApiError>;
}

impl RollPredrawClient for deadpool_postgres::Object {
    async fn predraw_execute(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<u64, ApiError> {
        self.predraw_execute(sql, params).await.map_err(db::query_error)
    }

    async fn predraw_query_opt(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Option<tokio_postgres::Row>, ApiError> {
        self.predraw_query_opt(sql, params).await.map_err(db::query_error)
    }

    async fn predraw_query(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Vec<tokio_postgres::Row>, ApiError> {
        self.predraw_query(sql, params).await.map_err(db::query_error)
    }
}

impl RollPredrawClient for tokio_postgres::Client {
    async fn predraw_execute(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<u64, ApiError> {
        self.predraw_execute(sql, params).await.map_err(db::query_error)
    }

    async fn predraw_query_opt(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Option<tokio_postgres::Row>, ApiError> {
        self.predraw_query_opt(sql, params).await.map_err(db::query_error)
    }

    async fn predraw_query(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Vec<tokio_postgres::Row>, ApiError> {
        self.predraw_query(sql, params).await.map_err(db::query_error)
    }
}

impl<'a> RollPredrawClient for tokio_postgres::Transaction<'a> {
    async fn predraw_execute(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<u64, ApiError> {
        self.predraw_execute(sql, params).await.map_err(db::query_error)
    }

    async fn predraw_query_opt(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Option<tokio_postgres::Row>, ApiError> {
        self.predraw_query_opt(sql, params).await.map_err(db::query_error)
    }

    async fn predraw_query(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Vec<tokio_postgres::Row>, ApiError> {
        self.predraw_query(sql, params).await.map_err(db::query_error)
    }
}

impl<T: RollPredrawClient + ?Sized> RollPredrawClient for &T {
    async fn predraw_execute(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<u64, ApiError> {
        (*self).predraw_execute(sql, params).await
    }

    async fn predraw_query_opt(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Option<tokio_postgres::Row>, ApiError> {
        (*self).predraw_query_opt(sql, params).await
    }

    async fn predraw_query(
        &self,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Vec<tokio_postgres::Row>, ApiError> {
        (*self).predraw_query(sql, params).await
    }
}

/// One stored pre-drawn next roll for a single (reader, branch) pair.
#[derive(Debug, Clone, PartialEq)]
pub struct RollPredraw {
    pub user_id: i32,
    pub branch: String,
    pub source_offer: Option<i64>,
    pub pool_version: i64,
    pub die: i32,
    pub thread_id: i32,
    pub issue_id: Option<i32>,
    pub sequence: Value,
    pub armed: bool,
}

fn map_row(row: &tokio_postgres::Row) -> Result<RollPredraw, ApiError> {
    Ok(RollPredraw {
        user_id: row.try_get(0).map_err(db::query_error)?,
        branch: row.try_get(1).map_err(db::query_error)?,
        source_offer: row.try_get(2).map_err(db::query_error)?,
        pool_version: row.try_get(3).map_err(db::query_error)?,
        die: row.try_get(4).map_err(db::query_error)?,
        thread_id: row.try_get(5).map_err(db::query_error)?,
        issue_id: row.try_get(6).map_err(db::query_error)?,
        sequence: row.try_get(7).map_err(db::query_error)?,
        armed: row.try_get(8).map_err(db::query_error)?,
    })
}

const SELECT_COLUMNS: &str =
    "user_id, branch, source_offer, pool_version, die, thread_id, issue_id, sequence, armed";

/// Insert or replace the pre-drawn row for one (reader, branch) pair.
#[allow(clippy::too_many_arguments)]
pub async fn upsert(
    client: impl RollPredrawClient,
    user_id: i32,
    branch: &str,
    source_offer: Option<i64>,
    pool_version: i64,
    die: i32,
    thread_id: i32,
    issue_id: Option<i32>,
    sequence: &Value,
) -> Result<(), ApiError> {
    client
        .predraw_execute(
            "INSERT INTO public.roll_predraws \
                (user_id, branch, source_offer, pool_version, die, thread_id, issue_id, sequence) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             ON CONFLICT (user_id, branch) DO UPDATE SET \
                source_offer = EXCLUDED.source_offer, \
                pool_version = EXCLUDED.pool_version, \
                die = EXCLUDED.die, \
                thread_id = EXCLUDED.thread_id, \
                issue_id = EXCLUDED.issue_id, \
                sequence = EXCLUDED.sequence, \
                armed = false",
            &[&user_id, &branch, &source_offer, &pool_version, &die, &thread_id, &issue_id, &sequence],
        )
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// Read the pre-drawn row for one (reader, branch) pair, if any.
pub async fn get(
    client: impl RollPredrawClient,
    user_id: i32,
    branch: &str,
) -> Result<Option<RollPredraw>, ApiError> {
    let row = client
        .predraw_query_opt(
            &format!("SELECT {SELECT_COLUMNS} FROM public.roll_predraws WHERE user_id = $1 AND branch = $2"),
            &[&user_id, &branch],
        )
        .await
        .map_err(db::query_error)?;
    row.map(|r| map_row(&r)).transpose()
}

/// Read every pre-drawn row for one reader.
pub async fn list_for_user(
    client: impl RollPredrawClient,
    user_id: i32,
) -> Result<Vec<RollPredraw>, ApiError> {
    let rows = client
        .predraw_query(
            &format!("SELECT {SELECT_COLUMNS} FROM public.roll_predraws WHERE user_id = $1"),
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    rows.iter().map(map_row).collect()
}

/// Arm one branch: set armed=true for it and delete all sibling branches
/// in a single statement.
pub async fn arm(
    client: impl RollPredrawClient,
    user_id: i32,
    branch: &str,
) -> Result<(), ApiError> {
    client
        .predraw_execute(
            "WITH deleted AS ( \
                DELETE FROM public.roll_predraws \
                WHERE user_id = $1 AND branch <> $2 \
             ), updated AS ( \
                UPDATE public.roll_predraws \
                SET armed = true \
                WHERE user_id = $1 AND branch = $2 \
             ) \
             SELECT 1",
            &[&user_id, &branch],
        )
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// Consume the currently armed row, deleting it and returning it.
pub async fn take_armed(
    client: impl RollPredrawClient,
    user_id: i32,
) -> Result<Option<RollPredraw>, ApiError> {
    let rows = client
        .predraw_query(
            &format!(
                "DELETE FROM public.roll_predraws \
                 WHERE user_id = $1 AND armed = true \
                 RETURNING {SELECT_COLUMNS}"
            ),
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    if rows.is_empty() {
        return Ok(None);
    }
    map_row(&rows[0]).map(Some)
}

/// Delete every pre-drawn row for one reader.
pub async fn clear(client: impl RollPredrawClient, user_id: i32) -> Result<(), ApiError> {
    client
        .predraw_execute(
            "DELETE FROM public.roll_predraws WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(())
}

// Convenience for callers that hold an AppState.
pub async fn clear_for_state(state: &AppState, user_id: i32) -> Result<(), ApiError> {
    let client = db::checkout(state).await?;
    clear(&client, user_id).await
}
