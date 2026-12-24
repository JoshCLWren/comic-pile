//! Pre-drawn next Roll offers, one armed row per reader per branch (#7507).
//!
//! `roll_predraws` caches a single pre-computed offer so a Roll can be served
//! without re-running the eligibility draw. A writer upserts one row per
//! (user, branch); `arm` deletes that reader's other branches in one statement
//! and marks this row armed; `take_armed` atomically deletes and returns the
//! armed row, so two concurrent callers never both consume it; `clear` removes
//! all of a reader's pre-draws on sign-out or a pool reset.
//!
//! Every function is generic over [`tokio_postgres::GenericClient`] so it works
//! against a raw client, a transaction, or a pooled checkout, and every test
//! below runs against the committed migration schema in a disposable database.

#![forbid(unsafe_code)]

use crate::{db, ApiError};
use chrono::{DateTime, Utc};
use deadpool_postgres::GenericClient;
use serde_json::Value;
use tokio_postgres::Row;

/// One cached, possibly armed, pre-drawn next Roll offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Predraw {
    pub user_id: i32,
    pub branch: String,
    pub source_offer: Option<String>,
    pub pool_version: i64,
    pub die: i32,
    pub thread_id: Option<i32>,
    pub issue_id: Option<i32>,
    pub sequence: Value,
    pub armed: bool,
    pub created_at: DateTime<Utc>,
}

fn row_to_predraw(row: &Row) -> Predraw {
    Predraw {
        user_id: row.get(0),
        branch: row.get(1),
        source_offer: row.get(2),
        pool_version: row.get(3),
        die: row.get(4),
        thread_id: row.get(5),
        issue_id: row.get(6),
        sequence: row.get(7),
        armed: row.get(8),
        created_at: row.get(9),
    }
}

/// Insert or replace the cached pre-draw for one (user, branch).
///
/// `created_at` is caller-supplied so the stored timestamp is deterministic;
/// the schema also defaults it to `CURRENT_TIMESTAMP`.
const UPSERT_SQL: &str = "
INSERT INTO public.roll_predraws
    (user_id, branch, source_offer, pool_version, die, thread_id, issue_id, sequence, armed, created_at)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
ON CONFLICT (user_id, branch) DO UPDATE SET
    source_offer = EXCLUDED.source_offer,
    pool_version = EXCLUDED.pool_version,
    die = EXCLUDED.die,
    thread_id = EXCLUDED.thread_id,
    issue_id = EXCLUDED.issue_id,
    sequence = EXCLUDED.sequence,
    armed = EXCLUDED.armed,
    created_at = EXCLUDED.created_at";

pub(crate) async fn upsert(
    conn: &impl GenericClient,
    user_id: i32,
    branch: &str,
    source_offer: Option<&str>,
    pool_version: i64,
    die: i32,
    thread_id: Option<i32>,
    issue_id: Option<i32>,
    sequence: &Value,
    armed: bool,
    created_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    conn.execute(
        UPSERT_SQL,
        &[
            &user_id,
            &branch,
            &source_offer,
            &pool_version,
            &die,
            &thread_id,
            &issue_id,
            sequence,
            &armed,
            &created_at,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// The cached pre-draw for one (user, branch), or `None` when none exists.
const GET_SQL: &str = "
SELECT user_id, branch, source_offer, pool_version, die, thread_id, issue_id, sequence, armed, created_at
FROM public.roll_predraws
WHERE user_id = $1 AND branch = $2";

pub(crate) async fn get(
    conn: &impl GenericClient,
    user_id: i32,
    branch: &str,
) -> Result<Option<Predraw>, ApiError> {
    let row = conn
        .query_opt(GET_SQL, &[&user_id, &branch])
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| row_to_predraw(&row)))
}

/// Mark one branch armed for a reader and delete that reader's other branches.
///
/// The sibling deletion is a single statement. Both statements run in one
/// transaction so a reader never briefly has two armed pre-draws.
pub(crate) async fn arm(
    conn: &mut impl GenericClient,
    user_id: i32,
    branch: &str,
) -> Result<(), ApiError> {
    let tx = conn.transaction().await.map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM public.roll_predraws WHERE user_id = $1 AND branch <> $2",
        &[&user_id, &branch],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE public.roll_predraws SET armed = true WHERE user_id = $1 AND branch = $2",
        &[&user_id, &branch],
    )
    .await
    .map_err(db::query_error)?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(())
}

/// Atomically delete and return the armed pre-draw for one (user, branch).
///
/// `DELETE ... RETURNING` takes a row lock, so two concurrent callers consume
/// at most one pre-draw: the loser finds zero rows.
const TAKE_ARMED_SQL: &str = "
DELETE FROM public.roll_predraws
WHERE user_id = $1 AND branch = $2 AND armed = true
RETURNING user_id, branch, source_offer, pool_version, die, thread_id, issue_id, sequence, armed, created_at";

pub(crate) async fn take_armed(
    conn: &impl GenericClient,
    user_id: i32,
    branch: &str,
) -> Result<Option<Predraw>, ApiError> {
    let row = conn
        .query_opt(TAKE_ARMED_SQL, &[&user_id, &branch])
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| row_to_predraw(&row)))
}

/// Remove every pre-draw for one reader. Returns the number of rows deleted.
const CLEAR_SQL: &str = "DELETE FROM public.roll_predraws WHERE user_id = $1";

pub(crate) async fn clear(conn: &impl GenericClient, user_id: i32) -> Result<u64, ApiError> {
    let count = conn
        .execute(CLEAR_SQL, &[&user_id])
        .await
        .map_err(db::query_error)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, test_support::DB_LOCK, AppState};
    use std::sync::Arc;

    async fn test_state() -> Arc<AppState> {
        let url = crate::test_support::database_url().await;
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-predraw-test".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .expect("predraw test config");
        Arc::new(AppState::new(config).expect("predraw test state"))
    }

    fn predraw(user_id: i32, branch: &str) -> Predraw {
        Predraw {
            user_id,
            branch: branch.to_string(),
            source_offer: Some("offer-1".to_string()),
            pool_version: 3,
            die: 6,
            thread_id: Some(11),
            issue_id: Some(21),
            sequence: serde_json::json!({"landings": [1, 3], "resolving_face": 3, "direct_face": 5}),
            armed: false,
            created_at: Utc::now(),
        }
    }

    async fn seed_user(state: &AppState, user_id: i32) {
        let username = format!("reader-{user_id}");
        let connection = crate::db::checkout(state).await.expect("seed connection");
        connection
            .execute(
                "INSERT INTO users (id, username) VALUES ($1, $2) ON CONFLICT (id) DO NOTHING",
                &[&user_id, &username],
            )
            .await
            .expect("seed user");
        connection
            .execute(
                "INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status) \
                 VALUES ($1, $2, $3, 'comic', 1, 1, 'active') ON CONFLICT (id) DO NOTHING",
                &[&11_i32, &user_id, &"Thread 11"],
            )
            .await
            .expect("seed thread");
        connection
            .execute(
                "INSERT INTO issues (id, thread_id, issue_number, status, created_at, \"position\") \
                 VALUES ($1, $2, $3, 'active', CURRENT_TIMESTAMP, 1) ON CONFLICT (id) DO NOTHING",
                &[&21_i32, &11_i32, &"1"],
            )
            .await
            .expect("seed issue");
        drop(connection);
    }

    async fn upsert_default(state: &AppState, user_id: i32, branch: &str) {
        let connection = crate::db::checkout(state).await.expect("upsert connection");
        super::upsert(
            &connection,
            user_id,
            branch,
            Some("offer-1"),
            3,
            6,
            Some(11),
            Some(21),
            &serde_json::json!({"landings": [1, 3]}),
            false,
            Utc::now(),
        )
        .await
        .expect("upsert");
        drop(connection);
    }

    #[tokio::test]
    async fn upsert_then_get_round_trips() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        seed_user(&state, 7).await;

        let connection = crate::db::checkout(&state).await.expect("write connection");
        super::upsert(
            &connection,
            7,
            "main",
            Some("offer-1"),
            3,
            6,
            Some(11),
            Some(21),
            &serde_json::json!({"landings": [1, 3], "resolving_face": 3, "direct_face": 5}),
            false,
            Utc::now(),
        )
        .await
        .expect("upsert");
        drop(connection);

        let connection = crate::db::checkout(&state).await.expect("read connection");
        let got = super::get(&connection, 7, "main").await.expect("get");
        drop(connection);

        let got = got.expect("row present");
        assert_eq!(got.user_id, 7);
        assert_eq!(got.branch, "main");
        assert_eq!(got.source_offer, Some("offer-1".to_string()));
        assert_eq!(got.pool_version, 3);
        assert_eq!(got.die, 6);
        assert_eq!(got.thread_id, Some(11));
        assert_eq!(got.issue_id, Some(21));
        assert_eq!(
            got.sequence,
            serde_json::json!({"landings": [1, 3], "resolving_face": 3, "direct_face": 5})
        );
        assert!(!got.armed);
    }

    #[tokio::test]
    async fn get_returns_none_when_absent() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        seed_user(&state, 7).await;

        let connection = crate::db::checkout(&state).await.expect("connection");
        let got = super::get(&connection, 7, "main").await.expect("get");
        drop(connection);

        assert!(got.is_none());
    }

    #[tokio::test]
    async fn upsert_replaces_existing_row() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        seed_user(&state, 7).await;

        upsert_default(&state, 7, "main").await;
        let connection = crate::db::checkout(&state).await.expect("write connection");
        super::upsert(
            &connection,
            7,
            "main",
            Some("offer-2"),
            9,
            20,
            Some(11),
            Some(21),
            &serde_json::json!({"landings": [2]}),
            true,
            Utc::now(),
        )
        .await
        .expect("upsert replace");
        drop(connection);

        let connection = crate::db::checkout(&state).await.expect("read connection");
        let got = super::get(&connection, 7, "main").await.expect("get");
        drop(connection);

        let got = got.expect("row present");
        assert_eq!(got.source_offer, Some("offer-2".to_string()));
        assert_eq!(got.pool_version, 9);
        assert_eq!(got.die, 20);
        assert_eq!(got.thread_id, Some(11));
        assert_eq!(got.issue_id, Some(21));
        assert!(got.armed);
    }

    #[tokio::test]
    async fn arm_deletes_siblings_and_marks_armed() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        seed_user(&state, 7).await;

        upsert_default(&state, 7, "main").await;
        upsert_default(&state, 7, "queue").await;

        let mut connection = crate::db::checkout(&state).await.expect("arm connection");
        super::arm(&mut connection, 7, "queue").await.expect("arm");
        drop(connection);

        // The armed branch survives and is armed.
        let connection = crate::db::checkout(&state).await.expect("read connection");
        let armed = super::get(&connection, 7, "queue").await.expect("get queue");
        drop(connection);
        let armed = armed.expect("queue row present");
        assert!(armed.armed);

        // The sibling branch is gone.
        let connection = crate::db::checkout(&state).await.expect("read connection 2");
        let sibling = super::get(&connection, 7, "main").await.expect("get main");
        drop(connection);
        assert!(sibling.is_none());
    }

    #[tokio::test]
    async fn take_armed_returns_and_consumes() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        seed_user(&state, 7).await;

        upsert_default(&state, 7, "main").await;
        let mut connection = crate::db::checkout(&state).await.expect("arm connection");
        super::arm(&mut connection, 7, "main").await.expect("arm");
        drop(connection);

        let connection = crate::db::checkout(&state).await.expect("take connection");
        let taken = super::take_armed(&connection, 7, "main").await.expect("take armed");
        drop(connection);

        let taken = taken.expect("armed row taken");
        assert_eq!(taken.user_id, 7);
        assert_eq!(taken.branch, "main");
        assert!(taken.armed);

        // Single-use: nothing armed remains.
        let connection = crate::db::checkout(&state).await.expect("take connection 2");
        let taken = super::take_armed(&connection, 7, "main").await.expect("take armed again");
        drop(connection);
        assert!(taken.is_none());
    }

    #[tokio::test]
    async fn take_armed_single_use_under_concurrency() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        seed_user(&state, 7).await;

        upsert_default(&state, 7, "main").await;
        let mut connection = crate::db::checkout(&state).await.expect("arm connection");
        super::arm(&mut connection, 7, "main").await.expect("arm");
        drop(connection);

        // Two concurrent callers against two separate connections; exactly one
        // consumes the single armed row.
        let conn_a = crate::db::checkout(&state).await.expect("conn a");
        let conn_b = crate::db::checkout(&state).await.expect("conn b");
        let (a, b) = tokio::join!(
            async move { super::take_armed(&conn_a, 7, "main").await },
            async move { super::take_armed(&conn_b, 7, "main").await },
        );
        let a = a.expect("take a");
        let b = b.expect("take b");
        let got = [a.is_some(), b.is_some()];
        assert_eq!(got.iter().filter(|&&v| v).count(), 1, "exactly one caller takes the row");
    }

    #[tokio::test]
    async fn clear_removes_all_for_user() {
        let _guard = DB_LOCK.lock().await;
        let state = test_state().await;
        crate::test_support::reset(&state).await;
        seed_user(&state, 7).await;
        seed_user(&state, 8).await;

        upsert_default(&state, 7, "main").await;
        upsert_default(&state, 7, "queue").await;
        upsert_default(&state, 8, "main").await;

        let connection = crate::db::checkout(&state).await.expect("clear connection");
        let count = super::clear(&connection, 7).await.expect("clear");
        drop(connection);
        assert_eq!(count, 2);

        let connection = crate::db::checkout(&state).await.expect("read connection");
        let user7 = super::get(&connection, 7, "main").await.expect("get user7 main");
        let user7_queue = super::get(&connection, 7, "queue").await.expect("get user7 queue");
        let user8 = super::get(&connection, 8, "main").await.expect("get user8 main");
        drop(connection);
        assert!(user7.is_none());
        assert!(user7_queue.is_none());
        assert!(user8.is_some());
    }
}
