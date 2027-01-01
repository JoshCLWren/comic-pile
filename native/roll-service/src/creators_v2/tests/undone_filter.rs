//! #7928: the creators_v2 readers filter undone rate events through the typed
//! `events.undone_by_snapshot_id` column. On a dual-written fixture (one active
//! and one undone rating, both issue-backed and thread-only), every moved read
//! returns rows identical to the retired JSON filter and drops the undone event.

use super::super::affinity_loading::POPULATION_SQL;
use super::super::creators_v2_identity;
use super::super::library_load::{LIBRARY_RATINGS, LIBRARY_THREAD_RATINGS};
use crate::test_support::{reset_for_test, test_state};
use tokio_postgres::types::ToSql;
use tokio_postgres::Row;

const COLUMN_FILTER: &str = "ev.undone_by_snapshot_id IS NULL";
const JSON_FILTER: &str = "ev.context->>'undone_by_snapshot_id' IS NULL";

fn json_variant(sql: &str) -> String {
    assert!(
        sql.contains(COLUMN_FILTER),
        "reader SQL must filter through the typed column: {sql}"
    );
    sql.replace(COLUMN_FILTER, JSON_FILTER)
}

async fn rows(
    conn: &deadpool_postgres::Object,
    sql: &str,
    binds: &[&(dyn ToSql + Sync)],
) -> Vec<Row> {
    conn.query(sql, binds).await.expect("query rows")
}

fn coverage_rows(rows: &[Row]) -> Vec<(i64, i64, i64, i64, i64, i64)> {
    rows.iter()
        .map(|row| {
            (
                row.get(0),
                row.get(1),
                row.get(2),
                row.get(3),
                row.get(4),
                row.get(5),
            )
        })
        .collect()
}

type PopulationRow = (i64, i64, i16, Option<f64>, Option<i64>);

fn population_rows(rows: &[Row]) -> Vec<PopulationRow> {
    rows.iter()
        .map(|row| {
            (
                row.get(0),
                row.get(1),
                row.get(2),
                row.get(3),
                row.get(4),
            )
        })
        .collect()
}

fn rating_rows(rows: &[Row]) -> Vec<(i64, f64)> {
    rows.iter().map(|row| (row.get(0), row.get(1))).collect()
}

fn thread_rating_rows(rows: &[Row]) -> Vec<(i64, f64)> {
    rows.iter().map(|row| (row.get(1), row.get(2))).collect()
}

async fn seed(state: &crate::AppState) {
    let conn = crate::db::checkout(state).await.expect("seed connection");
    conn.batch_execute(
        "INSERT INTO users (id, username) VALUES (1, 'undone-filter-reader');
         INSERT INTO threads (id, title, issues_remaining, queue_position, status, user_id)
         VALUES (10, 'Series A', 2, 1, 'active', 1);
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (101, 10, '1', 'read', NOW(), 1),
                (102, 10, '2', 'read', NOW(), 2),
                (103, 10, '3', 'unread', NOW(), 3);
         INSERT INTO events
             (user_id, type, timestamp, thread_id, issue_id, rating, context, undone_by_snapshot_id)
         VALUES
             (1, 'rate', NOW(), 10, 101, 4.0, NULL, NULL),
             (1, 'rate', NOW(), 10, 102, 2.0,
              '{\"undone_by_snapshot_id\": 9001}'::json, 9001),
             (1, 'rate', NOW(), 10, NULL, 3.0, NULL, NULL),
             (1, 'rate', NOW(), 10, NULL, 1.0,
              '{\"undone_by_snapshot_id\": 9002}'::json, 9002);",
    )
    .await
    .expect("seed undone-event fixture");
}

#[tokio::test]
async fn creators_v2_readers_exclude_undone_events_through_the_typed_column() {
    let state = test_state(1).await.expect("local test database");
    let _guard = reset_for_test(&state).await;
    seed(&state).await;
    let conn = crate::db::checkout(&state)
        .await
        .expect("fixture connection");

    let coverage_sql = creators_v2_identity::coverage_sql();
    let column_coverage = coverage_rows(&rows(&conn, &coverage_sql, &[&1i32]).await);
    let json_sql = json_variant(&coverage_sql);
    let json_coverage = coverage_rows(&rows(&conn, &json_sql, &[&1i32]).await);
    assert_eq!(column_coverage, json_coverage);
    assert_eq!(
        column_coverage,
        vec![(1, 0, 1, 0, 1, 0)],
        "only issue 101 is rated; undone 102 counts read-unrated"
    );

    let binds: [&(dyn ToSql + Sync); 3] = [&1i32, &103i64, &100_001i64];
    let column_population = population_rows(&rows(&conn, POPULATION_SQL, &binds).await);
    let json_population_sql = json_variant(POPULATION_SQL);
    let json_population = population_rows(&rows(&conn, &json_population_sql, &binds).await);
    assert_eq!(column_population, json_population);
    assert!(
        column_population
            .iter()
            .filter_map(|row| row.4)
            .all(|epoch| epoch > 0),
        "the folded rated_at epoch must be a positive timestamp"
    );
    assert_eq!(
        column_population
            .iter()
            .map(|row| (row.0, row.1, row.2, row.3, row.4.is_some()))
            .collect::<Vec<_>>(),
        vec![
            (101, 10, 1, Some(4.0), true),
            (103, 10, 2, None, false),
        ],
        "the scoped population keeps the active-rated and target issues with their compact columns"
    );

    let no_issue_filter: Option<Vec<i64>> = None;
    let bind_rating: [&(dyn ToSql + Sync); 2] = [&1i32, &no_issue_filter];
    let column_ratings = rating_rows(&rows(&conn, LIBRARY_RATINGS, &bind_rating).await);
    let json_ratings_sql = json_variant(LIBRARY_RATINGS);
    let json_ratings = rating_rows(&rows(&conn, &json_ratings_sql, &bind_rating).await);
    assert_eq!(column_ratings, json_ratings);
    assert_eq!(column_ratings, vec![(101, 4.0)]);

    let thread_ids = vec![10i64];
    let bind_threads: [&(dyn ToSql + Sync); 2] = [&1i32, &thread_ids];
    let column_thread_ratings =
        thread_rating_rows(&rows(&conn, LIBRARY_THREAD_RATINGS, &bind_threads).await);
    let json_thread_ratings_sql = json_variant(LIBRARY_THREAD_RATINGS);
    let json_thread_ratings =
        thread_rating_rows(&rows(&conn, &json_thread_ratings_sql, &bind_threads).await);
    assert_eq!(column_thread_ratings, json_thread_ratings);
    assert_eq!(column_thread_ratings, vec![(10, 3.0)]);
}
