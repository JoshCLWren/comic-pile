//! Fixed-order rank guard tests for the global mapping writers (#7378,
//! #7474). They do not depend on timing: each test runs its writers one after
//! the other, in both orders, on both tables.

use super::series::{upsert_global_series_confirmed, upsert_global_series_confirmed_sql};
use super::{upsert_global_issue_confirmed, upsert_global_issue_confirmed_sql};
use crate::ApiError;


async fn seed(client: &tokio_postgres::Client) {
    client
        .batch_execute(
            r#"INSERT INTO users (id, username, created_at, is_admin, can_edit_comicvine) VALUES
                 (1, 'rank-user-1', now(), true, true),
                 (5, 'rank-user-5', now(), true, true);
               INSERT INTO external_identities (id, provider, entity_type, external_id,
                   external_url, metadata_json, created_at, updated_at) VALUES
                 (100, 'comicvine', 'series', '10', 'https://comicvine.example/volume/4050-10',
                  '{"name":"Rank Series","publisher":{"id":9,"name":""}}'::jsonb, now(), now()),
                 (200, 'comicvine', 'issue', 'issue-200', 'https://comicvine.example/issue-200',
                  '{"name":"Rank Issue","issue_number":"1"}'::jsonb, now(), now());"#,
        )
        .await
        .expect("seed rank guard fixture");
}

#[derive(Clone, Copy)]
enum Table {
    Series,
    Issue,
}

async fn upsert(
    client: &mut tokio_postgres::Client,
    table: Table,
    actor: i32,
) -> Result<i32, ApiError> {
    let tx = client.transaction().await.expect("transaction");
    let result = match table {
        Table::Series => {
            upsert_global_series_confirmed(&tx, actor, 100, "10", "user_confirmed").await
        }
        Table::Issue => {
            upsert_global_issue_confirmed(&tx, actor, 200, "issue-200", "user_confirmed").await
        }
    };
    if result.is_ok() {
        tx.commit().await.expect("commit");
    }
    result
}

async fn decider(client: &tokio_postgres::Client, table: Table) -> Option<i32> {
    let sql = match table {
        Table::Series => {
            "SELECT decided_by_user_id FROM global_comicvine_series_mappings \
             WHERE identity_key = 'identity:comicvine:series:10'"
        }
        Table::Issue => {
            "SELECT decided_by_user_id FROM global_comicvine_issue_mappings \
             WHERE identity_key = 'identity:comicvine:issue:issue-200'"
        }
    };
    client
        .query_one(sql, &[])
        .await
        .expect("read global decision")
        .get(0)
}

/// User 5 decides first, then user 1 overrides through the rank-guarded
/// `DO UPDATE`. Then user 5 tries again and is denied.
async fn assert_user_1_wins_in_both_orders(table: Table) {
    let state = crate::test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let _db = crate::test_support::reset_for_test(&state).await;
    let mut client = state.pool.get().await.expect("database connection");
    seed(&client).await;

    upsert(&mut client, table, 5)
        .await
        .expect("user 5 creates the decision");
    assert_eq!(decider(&client, table).await, Some(5));

    upsert(&mut client, table, 1)
        .await
        .expect("user 1 outranks user 5");
    assert_eq!(decider(&client, table).await, Some(1));

    let denied = upsert(&mut client, table, 5).await;
    assert!(
        matches!(denied, Err(ApiError::Forbidden(_))),
        "user 5 cannot replace user 1's decision"
    );
    assert_eq!(decider(&client, table).await, Some(1));
}

/// User 1 decides first. User 5 is denied and the decision stays with user 1.
async fn assert_user_5_cannot_follow_user_1(table: Table) {
    let state = crate::test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let _db = crate::test_support::reset_for_test(&state).await;
    let mut client = state.pool.get().await.expect("database connection");
    seed(&client).await;

    upsert(&mut client, table, 1)
        .await
        .expect("user 1 creates the decision");
    let denied = upsert(&mut client, table, 5).await;
    assert!(
        matches!(denied, Err(ApiError::Forbidden(_))),
        "user 5 cannot replace user 1's decision"
    );
    assert_eq!(decider(&client, table).await, Some(1));
}

#[tokio::test]
async fn series_rank_guard_user_5_then_user_1() {
    assert_user_1_wins_in_both_orders(Table::Series).await;
}

#[tokio::test]
async fn series_rank_guard_user_1_then_user_5() {
    assert_user_5_cannot_follow_user_1(Table::Series).await;
}

#[tokio::test]
async fn issue_rank_guard_user_5_then_user_1() {
    assert_user_1_wins_in_both_orders(Table::Issue).await;
}

#[tokio::test]
async fn issue_rank_guard_user_1_then_user_5() {
    assert_user_5_cannot_follow_user_1(Table::Issue).await;
}

/// User 1 decides first, then a lower-rank user 5 reaches the production SQL
/// upsert (bypassing the application pre-check, as a lost race would) and the
/// ON CONFLICT rank predicate leaves the row unchanged.
async fn assert_sql_predicate_rejects_lower_rank(table: Table) {
    let state = crate::test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let _db = crate::test_support::reset_for_test(&state).await;
    let mut client = state.pool.get().await.expect("database connection");
    seed(&client).await;

    upsert(&mut client, table, 1)
        .await
        .expect("user 1 creates the decision");
    assert_eq!(decider(&client, table).await, Some(1));

    let tx = client.transaction().await.expect("transaction");
    let denied = match table {
        Table::Series => {
            upsert_global_series_confirmed_sql(&tx, 5, 100, "10", "user_confirmed").await
        }
        Table::Issue => {
            upsert_global_issue_confirmed_sql(&tx, 5, 200, "issue-200", "user_confirmed").await
        }
    };
    assert!(
        matches!(denied, Err(ApiError::Forbidden(_))),
        "SQL rank predicate must reject lower-rank writer"
    );
    tx.rollback().await.expect("rollback denied attempt");

    assert_eq!(decider(&client, table).await, Some(1));
}

#[tokio::test]
async fn series_rank_guard_sql_predicate_rejects_lower_rank() {
    assert_sql_predicate_rejects_lower_rank(Table::Series).await;
}

#[tokio::test]
async fn issue_rank_guard_sql_predicate_rejects_lower_rank() {
    assert_sql_predicate_rejects_lower_rank(Table::Issue).await;
}
