//! Snapshot helpers for the #6517 global ComicVine mapping backfill tests.
//!
//! Snapshots are rendered as ordered `jsonb` text so comparing two runs is a
//! byte-level comparison of every selected row, including timestamps.
#![allow(dead_code)]

use crate::fixtures::MIGRATION_SQL;
use deadpool_postgres::Object;

/// Tables holding reader-owned state whose rows must survive the backfill
/// byte-identically. Threads/issues are snapshotted without the new global
/// mapping reference columns, which are the only intentional backfill writes.
pub const PERSONAL_TABLES: &[&str] = &[
    "threads",
    "issues",
    "user_preferences",
    "tags",
    "tag_assignments",
    "dependencies",
    "dependency_groups",
    "dependency_group_memberships",
    "reading_orders",
    "reading_order_items",
    "continuity_plans",
    "reading_plan_issues",
    "reading_plan_dependencies",
    "reading_plan_release_sources",
    "sessions",
    "events",
    "snapshots",
    "issue_read_operations",
    "issue_read_operation_items",
    "queue_exclusion_groups",
    "collection_exclusions",
];

/// Global mapping/conflict tables whose exact content proves idempotency.
pub const GLOBAL_TABLES: &[&str] = &[
    "global_comicvine_series_mappings",
    "global_comicvine_issue_mappings",
    "global_comicvine_mapping_conflicts",
];

fn snapshot_expression(table: &str) -> String {
    match table {
        "threads" => "to_jsonb(t) - 'global_series_mapping_id'".to_string(),
        "issues" => "to_jsonb(t) - 'global_issue_mapping_id'".to_string(),
        _ => "to_jsonb(t)".to_string(),
    }
}

async fn snapshot_tables(conn: &Object, tables: &[&str]) -> Vec<(String, String)> {
    let mut snapshot = Vec::with_capacity(tables.len());
    for table in tables {
        let expression = snapshot_expression(table);
        let sql = format!(
            "SELECT COALESCE(jsonb_agg({expression} ORDER BY {expression}::text), '[]'::jsonb)::text \
             FROM public.{table} AS t"
        );
        let rows: String = conn.query_one(&sql, &[]).await.expect("snapshot").get(0);
        snapshot.push(((*table).to_string(), rows));
    }
    snapshot
}

/// Byte-level snapshot of the reader-owned rows.
pub async fn personal_snapshot(conn: &Object) -> Vec<(String, String)> {
    snapshot_tables(conn, PERSONAL_TABLES).await
}

/// Exact snapshot of the global mapping layer.
pub async fn global_snapshot(conn: &Object) -> Vec<(String, String)> {
    snapshot_tables(conn, GLOBAL_TABLES).await
}

/// Full threads/issues rows including the global mapping references.
pub async fn personal_reference_snapshot(conn: &Object) -> Vec<(String, String)> {
    let mut snapshot = Vec::new();
    for table in ["threads", "issues"] {
        let sql = format!(
            "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t)::text), '[]'::jsonb)::text \
             FROM public.{table} AS t"
        );
        let rows: String = conn
            .query_one(&sql, &[])
            .await
            .expect("reference snapshot")
            .get(0);
        snapshot.push((table.to_string(), rows));
    }
    snapshot
}

/// Text rendering of the reconciliation report, used for no-op comparison and
/// for asserting that every user 1 confirmed id is retained or conflicted.
pub async fn reconciliation_snapshot(conn: &Object) -> String {
    conn.query_one(
        "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t)::text), '[]'::jsonb)::text \
         FROM public.global_comicvine_mapping_reconciliation_v AS t",
        &[],
    )
    .await
    .expect("reconciliation snapshot")
    .get(0)
}

/// Run the backfill migration exactly as production would apply it.
pub async fn run_backfill(conn: &Object) {
    conn.batch_execute(MIGRATION_SQL)
        .await
        .expect("apply V15 backfill migration");
}

/// Fetch a single text column from a one-row query.
pub async fn query_text(conn: &Object, sql: &str) -> String {
    conn.query_one(sql, &[]).await.expect("query text").get(0)
}

/// Fetch a single integer column from a one-row query.
pub async fn query_int(conn: &Object, sql: &str) -> i64 {
    conn.query_one(sql, &[]).await.expect("query int").get(0)
}
