//! One retry for a global ComicVine mapping upsert that loses a race on its
//! other unique key (#7474).
//!
//! Each global mapping table has two unique keys: `identity_key` and
//! `external_identity_id`. `ON CONFLICT` arbitrates on one of them only. When
//! two writers insert the same identity at the same time, both can pass the
//! arbiter check. The loser then fails on the other key with SQLSTATE 23505
//! instead of reaching the rank-guarded `DO UPDATE`. By then the winner has
//! committed. So the statement runs under a savepoint and, on 23505 only,
//! rolls back to the savepoint and runs once more. The retry sees the
//! committed row on its arbiter key and applies the same rank guard. Writes
//! made earlier in the transaction are kept.

use std::future::Future;

use tokio_postgres::error::SqlState;
use tokio_postgres::types::ToSql;
use tokio_postgres::{Error, Row, Transaction};

const SAVEPOINT: &str = "global_comicvine_mapping_upsert";

fn is_unique_violation(error: &Error) -> bool {
    error.code() == Some(&SqlState::UNIQUE_VIOLATION)
}

async fn once_more_on_unique_violation<T, F, Fut>(
    tx: &Transaction<'_>,
    mut statement: F,
) -> Result<T, Error>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, Error>>,
{
    tx.batch_execute(&format!("SAVEPOINT {SAVEPOINT}")).await?;
    let result = match statement().await {
        Err(error) if is_unique_violation(&error) => {
            tx.batch_execute(&format!("ROLLBACK TO SAVEPOINT {SAVEPOINT}"))
                .await?;
            statement().await
        }
        other => other,
    };
    if result.is_ok() {
        tx.batch_execute(&format!("RELEASE SAVEPOINT {SAVEPOINT}"))
            .await?;
    }
    result
}

/// `query_opt` for a global mapping upsert, retried once on SQLSTATE 23505.
pub(crate) async fn query_opt_mapping_upsert(
    tx: &Transaction<'_>,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
) -> Result<Option<Row>, Error> {
    once_more_on_unique_violation(tx, || tx.query_opt(sql, params)).await
}

/// `execute` for a global mapping upsert, retried once on SQLSTATE 23505.
pub(crate) async fn execute_mapping_upsert(
    tx: &Transaction<'_>,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
) -> Result<u64, Error> {
    once_more_on_unique_violation(tx, || tx.execute(sql, params)).await
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// Identity 101 already has a committed mapping, so inserting it again
    /// fails with a real SQLSTATE 23505, like a lost race does.
    async fn seed(client: &tokio_postgres::Client) {
        client
            .batch_execute(
                r#"INSERT INTO external_identities (id, provider, entity_type, external_id,
                     external_url, metadata_json, created_at, updated_at) VALUES
                     (100, 'comicvine', 'series', '10', 'https://comicvine.example/volume/4050-10',
                      '{"name":"Retry Series"}'::jsonb, now(), now()),
                     (101, 'comicvine', 'series', '11', 'https://comicvine.example/volume/4050-11',
                      '{"name":"Committed Series"}'::jsonb, now(), now()),
                     (102, 'comicvine', 'series', '12', 'https://comicvine.example/volume/4050-12',
                      '{"name":"Earlier Write"}'::jsonb, now(), now());
                   INSERT INTO global_comicvine_series_mappings
                     (identity_key, external_identity_id, edition_key, publisher_key, volume_key,
                      status, provenance_source)
                   VALUES ('identity:comicvine:series:11', 101, 'series-edition:comicvine:11',
                           '', '11', 'confirmed', 'committed');"#,
            )
            .await
            .expect("seed retry fixture");
    }

    const LOSES_RACE: &str = "INSERT INTO global_comicvine_series_mappings \
            (identity_key, external_identity_id, edition_key, publisher_key, volume_key, \
             status, provenance_source) \
         VALUES ('identity:comicvine:series:11', 101, 'series-edition:comicvine:11-again', \
                 '', '11', 'confirmed', 'lost')";

    const UPSERT: &str = "INSERT INTO global_comicvine_series_mappings \
            (identity_key, external_identity_id, edition_key, publisher_key, volume_key, \
             status, provenance_source) \
         VALUES ('identity:comicvine:series:10', 100, 'series-edition:comicvine:10', \
                 '', '10', 'confirmed', 'retried') \
         ON CONFLICT (identity_key) DO NOTHING";

    /// The identity key does not match the identity, so the key trigger
    /// rejects it with SQLSTATE 23514.
    const CHECK_FAILS: &str = "INSERT INTO global_comicvine_series_mappings \
            (identity_key, external_identity_id, edition_key, publisher_key, volume_key, \
             status, provenance_source) \
         VALUES ('identity:comicvine:series:10', 101, 'series-edition:comicvine:mismatch', \
                 '', '10', 'confirmed', 'mismatch')";

    /// Run the helper with a statement that changes per attempt. Returns the
    /// result and the number of attempts.
    async fn run(
        tx: &Transaction<'_>,
        statements: &[&'static str],
    ) -> (Result<u64, Error>, usize) {
        let attempts = Cell::new(0);
        let result = once_more_on_unique_violation(tx, || {
            let attempt = attempts.get();
            attempts.set(attempt + 1);
            tx.execute(statements[attempt.min(statements.len() - 1)], &[])
        })
        .await;
        (result, attempts.get())
    }

    async fn earlier_write(tx: &Transaction<'_>) {
        tx.execute(
            "UPDATE external_identities SET external_url = 'earlier-write' WHERE id = 102",
            &[],
        )
        .await
        .expect("earlier write");
    }

    /// One lost race: the savepoint rollback keeps the earlier write, the
    /// retry runs once and the transaction commits both writes.
    #[tokio::test]
    async fn retry_once_keeps_earlier_writes_in_the_transaction() {
        let state = crate::test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&state).await;
        let mut client = state.pool.get().await.expect("database connection");
        seed(&client).await;

        let tx = client.transaction().await.expect("transaction");
        earlier_write(&tx).await;
        let (result, attempts) = run(&tx, &[LOSES_RACE, UPSERT]).await;
        assert_eq!(result.expect("the retry succeeds"), 1);
        assert_eq!(attempts, 2, "exactly one retry");
        tx.commit().await.expect("the transaction commits after the retry");

        let row = client
            .query_one(
                "SELECT (SELECT external_url FROM external_identities WHERE id = 102), \
                        (SELECT count(*) FROM global_comicvine_series_mappings \
                         WHERE provenance_source = 'retried'), \
                        (SELECT count(*) FROM global_comicvine_series_mappings \
                         WHERE provenance_source = 'lost')",
                &[],
            )
            .await
            .expect("read result");
        let result: (String, i64, i64) = (row.get(0), row.get(1), row.get(2));
        assert_eq!(result, ("earlier-write".to_owned(), 1, 0));
    }

    /// Two lost races: the retry runs once only and the caller gets 23505.
    #[tokio::test]
    async fn retry_runs_once_and_then_returns_the_unique_violation() {
        let state = crate::test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&state).await;
        let mut client = state.pool.get().await.expect("database connection");
        seed(&client).await;

        let tx = client.transaction().await.expect("transaction");
        let (result, attempts) = run(&tx, &[LOSES_RACE, LOSES_RACE, UPSERT]).await;
        let error = result.expect_err("a second lost race is not retried");
        assert!(is_unique_violation(&error), "the caller sees SQLSTATE 23505");
        assert_eq!(attempts, 2, "no third attempt");
        tx.rollback().await.expect("rollback");
    }

    /// Other errors are not retried, even when a retry would succeed.
    #[tokio::test]
    async fn other_errors_are_not_retried() {
        let state = crate::test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&state).await;
        let mut client = state.pool.get().await.expect("database connection");
        seed(&client).await;

        let tx = client.transaction().await.expect("transaction");
        let (result, attempts) = run(&tx, &[CHECK_FAILS, UPSERT]).await;
        let error = result.expect_err("a check violation is returned");
        assert_eq!(error.code(), Some(&SqlState::CHECK_VIOLATION));
        assert_eq!(attempts, 1, "no retry");
        tx.rollback().await.expect("rollback");
    }

    /// Success needs no retry and releases the savepoint.
    #[tokio::test]
    async fn success_runs_once() {
        let state = crate::test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&state).await;
        let mut client = state.pool.get().await.expect("database connection");
        seed(&client).await;

        let tx = client.transaction().await.expect("transaction");
        let (result, attempts) = run(&tx, &[UPSERT]).await;
        assert_eq!(result.expect("insert"), 1);
        assert_eq!(attempts, 1);
        tx.commit().await.expect("commit");
    }
}
