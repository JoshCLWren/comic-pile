//! Pre-drawn next rolls, one row per branch (#7507).
//!
//! Each reader stores up to four pre-drawn offers (fresh, liked, not_liked,
//! snooze). The click is then a cheap `take_armed` instead of re-loading
//! every input the draw needs.
//!
//! `pool_version` comes from `roll_pool_version()` at draw time (#7501) so
//! the browser can validate the pre-drawn set against the same cheap ETag as
//! `GET /api/v2/roll/eligible-issue-ids`.

use crate::{db, ApiError};
use chrono::Utc;
use serde_json::Value;
use tokio_postgres::Transaction;

/// One pre-drawn roll, as stored.
#[derive(Debug, Clone)]
pub(crate) struct Predraw {
    pub user_id: i32,
    pub branch: String,
    pub source_offer: Option<i64>,
    pub pool_version: i64,
    pub die: i32,
    pub thread_id: i32,
    pub issue_id: Option<i32>,
    pub sequence: Value,
    pub armed: bool,
    pub created_at: chrono::DateTime<Utc>,
}

/// Insert or replace one pre-drawn branch row.
///
/// Re-arms nothing: a freshly upserted row starts disarmed, so only an
/// explicit `arm` makes it eligible for `take_armed`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn upsert(
    tx: &Transaction<'_>,
    user_id: i32,
    branch: &str,
    source_offer: Option<i64>,
    pool_version: i64,
    die: i32,
    thread_id: i32,
    issue_id: Option<i32>,
    sequence: &Value,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO roll_predraws
             (user_id, branch, source_offer, pool_version, die, thread_id,
              issue_id, sequence, armed)
          VALUES ($1, $2, $3, $4, $5, $6, $7, $8::jsonb, false)
          ON CONFLICT (user_id, branch) DO UPDATE
          SET source_offer = EXCLUDED.source_offer,
              pool_version = EXCLUDED.pool_version,
              die = EXCLUDED.die,
              thread_id = EXCLUDED.thread_id,
              issue_id = EXCLUDED.issue_id,
              sequence = EXCLUDED.sequence,
              armed = false,
              created_at = now()",
        &[
            &(user_id as i64),
            &branch,
            &source_offer,
            &pool_version,
            &die,
            &thread_id,
            &issue_id,
            &sequence.to_string(),
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Get one pre-drawn branch row, or `None` when none is stored.
pub(crate) async fn get(
    conn: &impl tokio_postgres::GenericClient,
    user_id: i32,
    branch: &str,
) -> Result<Option<Predraw>, ApiError> {
    let row = match conn
        .query_opt(
            "SELECT user_id, branch, source_offer, pool_version, die,
                    thread_id, issue_id, sequence::text, armed, created_at
             FROM roll_predraws
             WHERE user_id = $1 AND branch = $2",
            &[&(user_id as i64), &branch],
        )
        .await
        .map_err(db::query_error)?
    {
        Some(row) => row,
        None => return Ok(None),
    };
    let user_id_val: i64 = row.try_get(0).map_err(db::query_error)?;
    let sequence_text: String = row.get(7);
    let sequence: Value = serde_json::from_str(&sequence_text).map_err(|error| {
        ApiError::Internal(format!("invalid stored pre-draw sequence: {error}"))
    })?;
    Ok(Some(Predraw {
        user_id: user_id_val as i32,
        branch: row.get(1),
        source_offer: row.try_get(2).map_err(db::query_error)?,
        pool_version: row.get(3),
        die: row.get(4),
        thread_id: row.get(5),
        issue_id: row.try_get(6).map_err(db::query_error)?,
        sequence,
        armed: row.get(8),
        created_at: row.get(9),
    }))
}

/// Arm one branch for this reader and disarm the others in one statement.
///
/// Only the named branch is left `armed = true`; every other branch for the
/// same reader is deleted. Returns the number of rows that were armed (0 or 1).
pub(crate) async fn arm(
    tx: &Transaction<'_>,
    user_id: i32,
    branch: &str,
) -> Result<u64, ApiError> {
    let count = tx
        .execute(
            "WITH armed AS (
                 UPDATE roll_predraws
                 SET armed = true
                 WHERE user_id = $1 AND branch = $2
                 RETURNING 1
             )
             DELETE FROM roll_predraws
             WHERE user_id = $1 AND branch <> $2",
            &[&(user_id as i64), &branch],
        )
        .await
        .map_err(db::query_error)?;
    Ok(count)
}

/// Take the armed pre-draw for this reader: delete it and return it.
///
/// Single-use: after this call the row is gone, so two concurrent callers
/// cannot both take the same armed row.
pub(crate) async fn take_armed(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<Option<Predraw>, ApiError> {
    let row = match tx
        .query_opt(
            "DELETE FROM roll_predraws
             WHERE user_id = $1 AND armed = true
             RETURNING user_id, branch, source_offer, pool_version, die,
                        thread_id, issue_id, sequence::text, armed, created_at",
            &[&(user_id as i64)],
        )
        .await
        .map_err(db::query_error)?
    {
        Some(row) => row,
        None => return Ok(None),
    };
    let user_id_val: i64 = row.try_get(0).map_err(db::query_error)?;
    let sequence_text: String = row.get(7);
    let sequence: Value = serde_json::from_str(&sequence_text).map_err(|error| {
        ApiError::Internal(format!("invalid stored pre-draw sequence: {error}"))
    })?;
    Ok(Some(Predraw {
        user_id: user_id_val as i32,
        branch: row.get(1),
        source_offer: row.try_get(2).map_err(db::query_error)?,
        pool_version: row.get(3),
        die: row.get(4),
        thread_id: row.get(5),
        issue_id: row.try_get(6).map_err(db::query_error)?,
        sequence,
        armed: row.get(8),
        created_at: row.get(9),
    }))
}

/// Delete every pre-drawn row for this reader.
pub(crate) async fn clear(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<u64, ApiError> {
    let count = tx
        .execute(
            "DELETE FROM roll_predraws WHERE user_id = $1",
            &[&(user_id as i64)],
        )
        .await
        .map_err(db::query_error)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{database_url, test_state, reset_for_test};
    use tokio_postgres::NoTls;

    /// Connect to the test database, seed two readers, and return the client.
    /// Each test runs in its own process under cargo-nextest with a private
    /// schema clone; within a process tests serialize on DB_LOCK.
    async fn client_fixture() -> tokio_postgres::Client {
        let _admin = crate::test_support::required_test_admin_url();
        let url = database_url().await;
        let state = test_state(2).await.expect("disposable PostgreSQL required");
        let _guard = reset_for_test(&state).await;
        let (client, connection) = tokio_postgres::connect(&url, NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute("INSERT INTO users (id, username) VALUES (1, 'reader-1')")
            .await
            .expect("seed reader 1");
        client
            .batch_execute("INSERT INTO users (id, username) VALUES (2, 'reader-2')")
            .await
            .expect("seed reader 2");
        client
    }

    fn sequence() -> Value {
        serde_json::json!({
            "face_landings": [4, 3, 1],
            "resolving_face": 1,
            "direct_face": 1
        })
    }

    #[tokio::test]
    async fn upsert_then_get_round_trips() {
        let mut client = client_fixture().await;
        let mut tx = client.transaction().await.expect("start transaction");
        let seq = sequence();
        upsert(
            &mut tx,
            1,
            "fresh",
            None,
            7,
            6,
            10,
            Some(100),
            &seq,
        )
        .await
        .expect("upsert");
        let got = get(&mut tx, 1, "fresh")
            .await
            .expect("get")
            .expect("row exists");
        assert_eq!(got.user_id, 1);
        assert_eq!(got.branch, "fresh");
        assert_eq!(got.source_offer, None);
        assert_eq!(got.pool_version, 7);
        assert_eq!(got.die, 6);
        assert_eq!(got.thread_id, 10);
        assert_eq!(got.issue_id, Some(100));
        assert_eq!(got.sequence, seq);
        assert!(!got.armed);
        drop(tx);
        drop(client);
    }

    #[tokio::test]
    async fn upsert_replaces_existing_row() {
        let mut client = client_fixture().await;
        let mut tx = client.transaction().await.expect("start transaction");
        upsert(&mut tx, 1, "liked", None, 1, 4, 20, None, &sequence())
            .await
            .expect("first upsert");
        upsert(&mut tx, 1, "liked", Some(42), 9, 20, 30, Some(300), &sequence())
            .await
            .expect("second upsert");
        let got = get(&mut tx, 1, "liked")
            .await
            .expect("get")
            .expect("row exists");
        assert_eq!(got.source_offer, Some(42));
        assert_eq!(got.pool_version, 9);
        assert_eq!(got.die, 20);
        assert_eq!(got.thread_id, 30);
        assert_eq!(got.issue_id, Some(300));
        assert!(!got.armed);
        drop(tx);
        drop(client);
    }

    #[tokio::test]
    async fn get_missing_branch_returns_none() {
        let mut client = client_fixture().await;
        let mut tx = client.transaction().await.expect("start transaction");
        let got = get(&mut tx, 1, "snooze").await.expect("get");
        assert!(got.is_none());
        drop(tx);
        drop(client);
    }

    #[tokio::test]
    async fn arm_sets_named_branch_and_deletes_siblings() {
        let mut client = client_fixture().await;
        let mut tx = client.transaction().await.expect("start transaction");
        upsert(&mut tx, 1, "fresh", None, 1, 4, 10, None, &sequence())
            .await
            .expect("upsert fresh");
        upsert(&mut tx, 1, "liked", None, 1, 4, 20, None, &sequence())
            .await
            .expect("upsert liked");
        upsert(&mut tx, 1, "not_liked", None, 1, 4, 30, None, &sequence())
            .await
            .expect("upsert not_liked");
        upsert(&mut tx, 1, "snooze", None, 1, 4, 40, None, &sequence())
            .await
            .expect("upsert snooze");

        let count = arm(&mut tx, 1, "liked").await.expect("arm");
        assert_eq!(count, 1, "exactly one row armed");

        let armed = take_armed(&mut tx, 1)
            .await
            .expect("take_armed")
            .expect("armed row exists");
        assert_eq!(armed.branch, "liked");
        assert!(armed.armed);

        // Siblings are gone: nothing left to take.
        let again = take_armed(&mut tx, 1).await.expect("second take");
        assert!(again.is_none(), "single-use take consumed the row");

        // The armed row itself is gone too.
        let gone = get(&mut tx, 1, "liked").await.expect("get after take");
        assert!(gone.is_none());
        drop(tx);
        drop(client);
    }

    #[tokio::test]
    async fn arm_deletes_all_other_branches() {
        let mut client = client_fixture().await;
        let mut tx = client.transaction().await.expect("start transaction");
        upsert(&mut tx, 1, "fresh", None, 1, 4, 10, None, &sequence())
            .await
            .expect("upsert fresh");
        upsert(&mut tx, 1, "snooze", None, 1, 4, 40, None, &sequence())
            .await
            .expect("upsert snooze");

        let count = arm(&mut tx, 1, "snooze").await.expect("arm");
        assert_eq!(count, 1);

        let fresh = get(&mut tx, 1, "fresh").await.expect("get fresh");
        assert!(fresh.is_none(), "sibling deleted by arm");
        let snooze = get(&mut tx, 1, "snooze").await.expect("get snooze");
        assert!(snooze.is_some_and(|r| r.armed), "named branch armed");
        drop(tx);
        drop(client);
    }

    #[tokio::test]
    async fn take_armed_is_single_use_under_concurrent_callers() {
        let mut client = client_fixture().await;
        let mut tx = client.transaction().await.expect("start transaction");
        upsert(&mut tx, 1, "fresh", None, 1, 4, 10, None, &sequence())
            .await
            .expect("upsert fresh");
        arm(&mut tx, 1, "fresh").await.expect("arm fresh");

        let first = take_armed(&mut tx, 1).await.expect("first take");
        assert!(first.is_some(), "first caller gets the armed row");

        let second = take_armed(&mut tx, 1).await.expect("second take");
        assert!(second.is_none(), "second caller finds nothing: single-use");
        drop(tx);
        drop(client);
    }

    #[tokio::test]
    async fn take_armed_without_armed_row_returns_none() {
        let mut client = client_fixture().await;
        let mut tx = client.transaction().await.expect("start transaction");
        upsert(&mut tx, 1, "fresh", None, 1, 4, 10, None, &sequence())
            .await
            .expect("upsert fresh");
        // Never armed.
        let taken = take_armed(&mut tx, 1).await.expect("take_armed");
        assert!(taken.is_none(), "nothing armed to take");
        drop(tx);
        drop(client);
    }

    #[tokio::test]
    async fn clear_removes_all_rows_for_user() {
        let mut client = client_fixture().await;
        let mut tx = client.transaction().await.expect("start transaction");
        upsert(&mut tx, 1, "fresh", None, 1, 4, 10, None, &sequence())
            .await
            .expect("upsert fresh");
        upsert(&mut tx, 1, "liked", None, 1, 4, 20, None, &sequence())
            .await
            .expect("upsert liked");

        let count = clear(&mut tx, 1).await.expect("clear");
        assert_eq!(count, 2);

        let fresh = get(&mut tx, 1, "fresh").await.expect("get fresh");
        assert!(fresh.is_none());
        let liked = get(&mut tx, 1, "liked").await.expect("get liked");
        assert!(liked.is_none());
        drop(tx);
        drop(client);
    }

    #[tokio::test]
    async fn clear_is_a_noop_for_unknown_user() {
        let mut client = client_fixture().await;
        let mut tx = client.transaction().await.expect("start transaction");
        let count = clear(&mut tx, 999).await.expect("clear unknown");
        assert_eq!(count, 0);
        drop(tx);
        drop(client);
    }

    #[tokio::test]
    async fn predraw_rows_are_owner_scoped() {
        let mut client = client_fixture().await;
        let mut tx = client.transaction().await.expect("start transaction");
        upsert(&mut tx, 1, "fresh", None, 1, 4, 10, None, &sequence())
            .await
            .expect("upsert reader 1");
        upsert(&mut tx, 2, "fresh", None, 1, 4, 20, None, &sequence())
            .await
            .expect("upsert reader 2");

        let got = get(&mut tx, 1, "fresh").await.expect("get reader 1");
        assert!(got.is_some_and(|r| r.user_id == 1));
        let got2 = get(&mut tx, 2, "fresh").await.expect("get reader 2");
        assert!(got2.is_some_and(|r| r.user_id == 2));
        drop(tx);
        drop(client);
    }
}
