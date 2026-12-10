//! Shared fixtures for the #6517 global ComicVine mapping backfill tests.
//!
//! The backfill migration is data-driven: these fixtures seed two users with
//! identical comics, agreeing and conflicting ComicVine confirmations in either
//! insertion order, nonconfirmed evidence, annual/volume ambiguity and personal
//! reader rows. Snapshot helpers prove reruns are no-ops and that personal rows
//! are byte-identical before and after the backfill.
#![allow(dead_code)]

use deadpool_postgres::Object;

/// Fixed timestamp so personal-row snapshots are stable and byte-comparable.
pub const FIXED_TS: &str = "2026-01-01T00:00:00Z";

/// The transactional backfill migration under test.
pub const MIGRATION_SQL: &str =
    include_str!("../../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");

/// A ComicVine provider identity with the metadata the edition keys derive from.
#[derive(Clone)]
pub struct Identity {
    pub id: i32,
    pub entity_type: &'static str,
    pub external_id: &'static str,
    pub publisher: &'static str,
    pub start_year: Option<i32>,
}

/// A personal reading thread (user 1 is the owner account).
#[derive(Clone)]
pub struct Thread {
    pub id: i32,
    pub user_id: i32,
    pub title: &'static str,
    pub queue_position: i32,
    pub last_rating: Option<f64>,
    pub status: &'static str,
}

/// A personal issue inside a thread.
#[derive(Clone)]
pub struct Issue {
    pub id: i32,
    pub thread_id: i32,
    pub number: &'static str,
    pub position: i32,
    pub status: &'static str,
    pub read_at: Option<&'static str>,
}

/// A per-user series mapping row.
#[derive(Clone)]
pub struct SeriesMapping {
    pub id: i32,
    pub thread_id: i32,
    pub identity_id: i32,
    pub status: &'static str,
}

/// A per-user issue mapping row.
#[derive(Clone)]
pub struct IssueMapping {
    pub id: i32,
    pub issue_id: i32,
    pub identity_id: i32,
    pub status: &'static str,
}

/// Declarative seed for one backfill scenario.
#[derive(Clone, Default)]
pub struct Fixture {
    pub identities: Vec<Identity>,
    pub threads: Vec<Thread>,
    pub issues: Vec<Issue>,
    pub series: Vec<SeriesMapping>,
    pub issue_mappings: Vec<IssueMapping>,
}

impl Fixture {
    pub async fn seed(&self, conn: &Object) {
        conn.batch_execute(
            "INSERT INTO public.users (id, username, email, password_hash, created_at) \
             VALUES (1, 'owner', 'owner@example.com', 'hash', '2026-01-01T00:00:00Z'), \
                    (2, 'other', 'other@example.com', 'hash', '2026-01-01T00:00:00Z')",
        )
        .await
        .expect("seed users");
        for identity in &self.identities {
            let metadata = match identity.start_year {
                Some(year) => format!(
                    r#"{{"publisher":"{}","start_year":"{year}"}}"#,
                    identity.publisher
                ),
                None => format!(r#"{{"publisher":"{}"}}"#, identity.publisher),
            };
            conn.execute(
                "INSERT INTO public.external_identities \
                 (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
                 VALUES ($1, 'comicvine', $2, $3, $4::text::json, $5::text::timestamptz, $5::text::timestamptz)",
                &[
                    &identity.id,
                    &identity.entity_type,
                    &identity.external_id,
                    &metadata,
                    &FIXED_TS,
                ],
            )
            .await
            .expect("seed external identity");
        }
        for thread in &self.threads {
            conn.execute(
                "INSERT INTO public.threads \
                 (id, user_id, title, format, issues_remaining, total_issues, queue_position, \
                  status, last_rating, created_at) \
                 VALUES ($1, $2, $3, 'Comic', 0, 1, $4, $5, $6, $7::text::timestamptz)",
                &[
                    &thread.id,
                    &thread.user_id,
                    &thread.title,
                    &thread.queue_position,
                    &thread.status,
                    &thread.last_rating,
                    &FIXED_TS,
                ],
            )
            .await
            .expect("seed thread");
        }
        for issue in &self.issues {
            conn.execute(
                "INSERT INTO public.issues \
                 (id, thread_id, issue_number, status, read_at, created_at, \"position\") \
                 VALUES ($1, $2, $3, $4, $5::text::timestamptz, $6::text::timestamptz, $7)",
                &[
                    &issue.id,
                    &issue.thread_id,
                    &issue.number,
                    &issue.status,
                    &issue.read_at,
                    &FIXED_TS,
                    &issue.position,
                ],
            )
            .await
            .expect("seed issue");
        }
        for mapping in &self.series {
            conn.execute(
                "INSERT INTO public.thread_external_series_mappings \
                 (id, thread_id, external_identity_id, status, evidence_source, confidence, \
                  created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, 'backfill-fixture', 0.9, $5::text::timestamptz, $5::text::timestamptz)",
                &[
                    &mapping.id,
                    &mapping.thread_id,
                    &mapping.identity_id,
                    &mapping.status,
                    &FIXED_TS,
                ],
            )
            .await
            .expect("seed series mapping");
        }
        for mapping in &self.issue_mappings {
            conn.execute(
                "INSERT INTO public.issue_external_identity_mappings \
                 (id, issue_id, external_identity_id, status, evidence_source, confidence, \
                  created_at, updated_at, evidence_json) \
                 VALUES ($1, $2, $3, $4, 'backfill-fixture', 0.9, $5::text::timestamptz, \
                         $5::text::timestamptz, '{}'::json)",
                &[
                    &mapping.id,
                    &mapping.issue_id,
                    &mapping.identity_id,
                    &mapping.status,
                    &FIXED_TS,
                ],
            )
            .await
            .expect("seed issue mapping");
        }
    }
}

/// Two users with identical Batman comics plus agreeing and conflicting
/// confirmations. `user_1_id_first` flips personal mapping id order so both
/// insertion orders are covered.
pub fn two_user_batman(user_1_id_first: bool) -> Fixture {
    let (user_1_id, user_2_id) = if user_1_id_first { (1, 2) } else { (2, 1) };
    Fixture {
        identities: vec![
            Identity {
                id: 9001,
                entity_type: "series",
                external_id: "cv-series-1",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9002,
                entity_type: "series",
                external_id: "cv-series-2",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9011,
                entity_type: "series",
                external_id: "cv-series-3",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9101,
                entity_type: "issue",
                external_id: "cv-issue-1",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9102,
                entity_type: "issue",
                external_id: "cv-issue-2",
                publisher: "DC",
                start_year: Some(2016),
            },
            Identity {
                id: 9111,
                entity_type: "issue",
                external_id: "cv-issue-3",
                publisher: "DC",
                start_year: Some(2016),
            },
        ],
        threads: vec![
            Thread {
                id: 100,
                user_id: 1,
                title: "Batman",
                queue_position: 1,
                last_rating: Some(4.5),
                status: "active",
            },
            Thread {
                id: 101,
                user_id: 2,
                title: "Batman",
                queue_position: 1,
                last_rating: Some(3.0),
                status: "active",
            },
            Thread {
                id: 102,
                user_id: 1,
                title: "Superman",
                queue_position: 2,
                last_rating: None,
                status: "active",
            },
            Thread {
                id: 103,
                user_id: 2,
                title: "Superman",
                queue_position: 2,
                last_rating: None,
                status: "active",
            },
        ],
        issues: vec![
            Issue {
                id: 1000,
                thread_id: 100,
                number: "1",
                position: 1,
                status: "read",
                read_at: Some(FIXED_TS),
            },
            Issue {
                id: 1001,
                thread_id: 101,
                number: "1",
                position: 1,
                status: "read",
                read_at: Some(FIXED_TS),
            },
            Issue {
                id: 1002,
                thread_id: 102,
                number: "1",
                position: 1,
                status: "unread",
                read_at: None,
            },
            Issue {
                id: 1003,
                thread_id: 103,
                number: "1",
                position: 1,
                status: "unread",
                read_at: None,
            },
        ],
        series: vec![
            SeriesMapping {
                id: user_1_id,
                thread_id: 100,
                identity_id: 9001,
                status: "confirmed",
            },
            SeriesMapping {
                id: user_2_id,
                thread_id: 101,
                identity_id: 9002,
                status: "confirmed",
            },
            SeriesMapping {
                id: 3,
                thread_id: 102,
                identity_id: 9011,
                status: "confirmed",
            },
            SeriesMapping {
                id: 4,
                thread_id: 103,
                identity_id: 9011,
                status: "confirmed",
            },
        ],
        issue_mappings: vec![
            IssueMapping {
                id: user_1_id,
                issue_id: 1000,
                identity_id: 9101,
                status: "confirmed",
            },
            IssueMapping {
                id: user_2_id,
                issue_id: 1001,
                identity_id: 9102,
                status: "confirmed",
            },
            IssueMapping {
                id: 3,
                issue_id: 1002,
                identity_id: 9111,
                status: "confirmed",
            },
            IssueMapping {
                id: 4,
                issue_id: 1003,
                identity_id: 9111,
                status: "confirmed",
            },
        ],
    }
}

/// Reader-owned rows the backfill must never rewrite: memberships, read status,
/// ratings, history, ordering, dependencies, snoozes and exclusions. Requires
/// threads 100/101 and issues 1000/1001/1002 from [`two_user_batman`].
pub async fn seed_personal_state(conn: &Object) {
    conn.batch_execute(
        "INSERT INTO public.user_preferences (id, user_id, theme, created_at, updated_at) \
         VALUES (1, 1, 'classic', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'); \
         INSERT INTO public.tags \
         (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at) \
         VALUES (1, 'favorite', 'favorite', 'user', 1, '#123456', \
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'); \
         INSERT INTO public.tag_assignments (id, tag_id, target_type, target_id, created_at) \
         VALUES (1, 1, 'thread', 100, '2026-01-01T00:00:00Z'); \
         INSERT INTO public.dependencies \
         (id, created_at, source_issue_id, target_issue_id, note, origin, classification, provenance) \
         VALUES (1, '2026-01-01T00:00:00Z', 1000, 1002, 'reads first', 'reader', 'A', 'fixture'); \
         INSERT INTO public.dependency_groups (id, user_id, name, created_at) \
         VALUES (1, 1, 'Reading order group', '2026-01-01T00:00:00Z'); \
         INSERT INTO public.dependency_group_memberships \
         (id, group_id, thread_id, issue_id, sequence_order) \
         VALUES (1, 1, 100, NULL, 1), (2, 1, NULL, 1000, 2); \
         INSERT INTO public.reading_orders (id, name, description, user_id) \
         VALUES (1, 'Order', 'desc', 1); \
         INSERT INTO public.reading_order_items (id, reading_order_id, thread_id, \"position\") \
         VALUES (1, 1, 100, 1); \
         INSERT INTO public.continuity_plans \
         (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at) \
         VALUES (1, 1, 'Plan', 'informational', '{}'::json, '{}'::json, \
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'); \
         INSERT INTO public.reading_plan_issues \
         (plan_id, occurrence_id, issue_id, lane_id, display_position, is_checkpoint) \
         VALUES (1, 'occ-1', 1000, 'main', 1, false); \
         INSERT INTO public.reading_plan_dependencies (plan_id, dependency_id, explanation) \
         VALUES (1, 1, 'why'); \
         INSERT INTO public.reading_plan_release_sources \
         (id, plan_id, thread_id, external_identity_id, enabled, last_synced_at, created_at, updated_at) \
         VALUES (1, 1, 100, 9001, true, '2026-01-01T00:00:00Z', \
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'); \
         INSERT INTO public.sessions \
         (id, started_at, ended_at, start_die, user_id, snoozed_thread_ids, skipped_thread_ids) \
         VALUES (1, '2026-01-01T00:00:00Z', '2026-01-01T01:00:00Z', 8, 1, \
                 '[101]'::json, '[102]'::json); \
         INSERT INTO public.events \
         (id, type, \"timestamp\", die, result, selected_thread_id, selection_method, rating, \
          issues_read, session_id, thread_id, issue_id, issue_number, user_id) \
         VALUES (1, 'roll', '2026-01-01T00:10:00Z', 8, 3, 100, 'manual', 4.5, 1, 1, 100, 1000, \
                 '1', 1); \
         INSERT INTO public.snapshots \
         (id, session_id, event_id, thread_states, created_at, description, session_state) \
         VALUES (1, 1, 1, '[]'::json, '2026-01-01T00:10:00Z', 'after roll', '{}'::json); \
         INSERT INTO public.issue_read_operations \
         (id, user_id, operation_type, created_at, undone_at) \
         VALUES (1, 1, 'bulk_mark_read', '2026-01-01T00:15:00Z', NULL); \
         INSERT INTO public.issue_read_operation_items \
         (id, operation_id, issue_id, thread_id, issue_number, previous_status, previous_read_at) \
         VALUES (1, 1, 1000, 100, '1', 'unread', NULL); \
         INSERT INTO public.queue_exclusion_groups \
         (id, user_id, source_kind, source_id, source_name, created_at) \
         VALUES (1, 1, 'reading_list', 1, 'Excluded', '2026-01-01T00:00:00Z'); \
         INSERT INTO public.collection_exclusions \
         (id, user_id, provider, external_volume_id, thread_id, issue_id, created_at) \
         VALUES (1, 1, NULL, NULL, 100, NULL, '2026-01-01T00:00:00Z');",
    )
    .await
    .expect("seed personal state");
}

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
