#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the #7640 additive reader-history normalization
//! (`U1798310287__reader_history_archive_tables`).
//!
//! The migration copies every existing `reader_history_records.row_data` row
//! into typed per-source archive tables, refuses malformed rows before copying,
//! keeps the copy idempotent, and serves `reader_history_events` from the typed
//! rows instead of the legacy JSON column.

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .expect("MIGRATE_TEST_DATABASE_URL is required for migration runner tests");
    local_server::assert_local_server(&url);
    url
}

fn with_database(url: &str, database: &str) -> String {
    let (head, tail) = url.rsplit_once('/').expect("URL has a database path");
    format!(
        "{head}/{database}{}",
        tail.find('?').map_or("", |index| &tail[index..])
    )
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_reader_history_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        let url = with_database(&admin_url(), &name);
        Scratch { name, url }
    }

    async fn client(&self) -> Client {
        connect(&self.url).await.unwrap()
    }

    async fn drop_database(&self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .await
            .unwrap();
    }
}

fn real_migrations() -> Vec<(i32, String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut migrations: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .expect("migrations directory")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem.split_once("__").expect("valid migration filename");
            let version: i32 = prefix.get(1..).expect("V/U prefix").parse().unwrap();
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    migrations.sort_by_key(|(version, _, _)| *version);
    migrations
}

fn target_sql(migrations: &[(i32, String, String)]) -> (i32, String) {
    migrations
        .iter()
        .find(|(_, name, _)| name.ends_with("__reader_history_archive_tables"))
        .map(|(version, _, sql)| (*version, sql.clone()))
        .expect("the #7640 reader history archive migration exists")
}

async fn run_before_target(client: &mut Client, migrations: &[(i32, String, String)], target: i32) {
    let refinery: Vec<refinery::Migration> = migrations
        .iter()
        .filter(|(version, _, _)| *version < target)
        .map(|(_, name, sql)| refinery::Migration::unapplied(name, sql).unwrap())
        .collect();
    let mut runner = refinery::Runner::new(&refinery);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
}

/// One row per source type, using the production key inventory.
const FIXTURE: &str = r#"
INSERT INTO public.reader_history_records
    (source_table, source_id, operation, reason, user_id, thread_id, issue_id, row_data)
VALUES
('issues', 101, 'delete', 'issue_deleted', 1, 201, 101, jsonb_build_object(
    'id', 101, 'thread_id', 201, 'issue_number', '1', 'status', 'read',
    'read_at', '2026-01-02T03:04:05Z'::timestamptz,
    'created_at', '2026-01-01T00:00:00Z'::timestamptz, 'position', 0,
    'catalog_issue_id', 9001::bigint, 'merged_into_issue_id', NULL::integer,
    'merged_at', NULL::timestamptz, 'issue_number_alias', '#1',
    'global_issue_mapping_id', 77, 'on_sale_date', DATE '2026-01-15')),
('threads', 201, 'delete', 'thread_deleted', 1, 201, NULL, jsonb_build_object(
    'id', 201, 'user_id', 1, 'title', 'Series', 'format', 'Comic',
    'status', 'active', 'queue_position', 1, 'queue_position_is_manual', true,
    'queue_order_key', 1234567890123::bigint, 'is_blocked', false,
    'issues_remaining', 3, 'publishing_run_complete', false, 'notes', 'note',
    'is_test', false, 'last_rating', 4.5, 'last_activity_at', '2026-01-02T03:04:05Z'::timestamptz,
    'catalog_series_id', 555::bigint, 'global_series_mapping_id', 66,
    'queue_exclusion_group_id', NULL::integer, 'created_at', '2026-01-01T00:00:00Z'::timestamptz,
    'total_issues', 4, 'next_unread_issue_id', 102, 'reading_progress', 'in_progress',
    'blocked_by_thread_ids', jsonb_build_array(7, 8),
    'blocked_by_issue_ids', jsonb_build_array(9),
    'manual_creator_credits', '[{"name":"Alan Moore","roles":["Writer","Artist"]},{"name":"Dave Gibbons","roles":[]}]'::jsonb)),
('events', 301, 'delete', 'event_deleted', 1, 201, 101, jsonb_build_object(
    'id', 301, 'type', 'rate', 'timestamp', '2026-01-02T03:04:05Z'::timestamptz,
    'die', 2, 'result', 1, 'selected_thread_id', 201, 'selection_method', 'manual',
    'rating', 4.5, 'issues_read', 1, 'queue_move', NULL::text, 'die_after', 2,
    'thread_id', 201, 'issue_id', 101, 'issue_number', '1',
    'recommendation_reason_codes', to_jsonb(ARRAY['a','b']::text[]),
    'source_roll_event_id', NULL::integer, 'recommendation_context', '{"x":1}'::jsonb,
    'context', '{"dice_command_key":"k"}'::jsonb, 'rolling_recommendation_context', NULL::jsonb,
    'user_id', 1, 'linked_roll_event_id', NULL::integer, 'rating_dice_event_id', NULL::integer,
    'dice_command_key', 'k', 'issue_command_key', NULL::text, 'roll_offer_key', NULL::text,
    'idempotency_key', NULL::text, 'event_source', 'ui', 'undone_by_snapshot_id', NULL::integer,
    'undo_of_issue_read_operation', NULL::bigint, 'session_id', NULL::integer)),
('issue_external_identity_mappings', 401, 'delete', 'issue_identity_mapping_deleted', 1, NULL, 101, jsonb_build_object(
    'id', 401, 'issue_id', 101, 'external_identity_id', 12, 'status', 'confirmed',
    'evidence_source', 'comicvine', 'confidence', 0.9,
    'created_at', '2026-01-01T00:00:00Z'::timestamptz, 'updated_at', '2026-01-02T00:00:00Z'::timestamptz,
    'rejection_reason', NULL::text, 'evidence_json', '{"a":1}'::jsonb)),
('thread_external_series_mappings', 501, 'delete', 'thread_series_mapping_deleted', 1, 201, NULL, jsonb_build_object(
    'id', 501, 'thread_id', 201, 'external_identity_id', 13, 'status', 'candidate',
    'evidence_source', 'comicvine', 'confidence', 0.5,
    'created_at', '2026-01-01T00:00:00Z'::timestamptz, 'updated_at', '2026-01-02T00:00:00Z'::timestamptz)),
('issue_metadata_corrections', 601, 'delete', 'issue_metadata_correction_deleted', 1, NULL, 101, jsonb_build_object(
    'id', 601, 'issue_id', 101, 'field_name', 'title', 'provider_value', 'p',
    'canonical_value', 'c', 'provenance', 'user_correction', 'created_by', 1,
    'reverted_at', NULL::timestamptz, 'created_at', '2026-01-01T00:00:00Z'::timestamptz,
    'updated_at', '2026-01-02T00:00:00Z'::timestamptz)),
('issue_read_operation_items', 701, 'delete', 'issue_read_operation_item_deleted', 1, 201, 101, jsonb_build_object(
    'id', 701::bigint, 'operation_id', 801::bigint, 'issue_id', 101, 'thread_id', 201,
    'issue_number', '1', 'previous_status', 'unread', 'previous_read_at', NULL::timestamptz));
"#;

async fn count(client: &Client, table: &str) -> i64 {
    client
        .query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
        .await
        .unwrap()
        .get(0)
}

/// Each typed row, with its child rows, holds what the journal JSON held.
async fn assert_typed_rows_equal_journal(client: &Client) {
    const CHILDREN: &str = "jsonb_build_object( \
        'blocked_by_thread_ids', (SELECT jsonb_agg(c.blocked_thread_id ORDER BY c.position) \
            FROM public.reader_history_blocked_thread_ids c \
            WHERE c.history_record_id = t.history_record_id), \
        'blocked_by_issue_ids', (SELECT jsonb_agg(c.blocked_issue_id ORDER BY c.position) \
            FROM public.reader_history_blocked_issue_ids c \
            WHERE c.history_record_id = t.history_record_id), \
        'manual_creator_credits', (SELECT jsonb_agg(jsonb_build_array(c.name, c.role) \
            ORDER BY c.position) FROM public.reader_history_manual_credits c \
            WHERE c.history_record_id = t.history_record_id))";
    for (source, table) in [
        ("issues", "reader_history_issues"),
        ("threads", "reader_history_threads"),
        ("events", "reader_history_events_archive"),
        (
            "issue_external_identity_mappings",
            "reader_history_issue_mappings",
        ),
        (
            "thread_external_series_mappings",
            "reader_history_series_mappings",
        ),
        (
            "issue_metadata_corrections",
            "reader_history_metadata_corrections",
        ),
        (
            "issue_read_operation_items",
            "reader_history_read_operation_items",
        ),
    ] {
        let children = if source == "threads" {
            CHILDREN
        } else {
            "'{}'::jsonb"
        };
        let row = client
            .query_one(
                &format!(
                    "SELECT r.row_data::text, \
                     ((to_jsonb(t) - ARRAY['history_record_id', 'reason', 'archived_at']) \
                      || {children})::text \
                     FROM public.reader_history_records r \
                     JOIN public.{table} t ON t.history_record_id = r.id \
                     WHERE r.source_table = '{source}'"
                ),
                &[],
            )
            .await
            .unwrap();
        let mut journal: serde_json::Value = row.get::<_, String>(0).parse().unwrap();
        let typed: serde_json::Value = row.get::<_, String>(1).parse().unwrap();
        if source == "threads" {
            // Credits are stored as one (name, role) row per role.
            journal["manual_creator_credits"] = serde_json::json!([
                ["Alan Moore", "Writer"],
                ["Alan Moore", "Artist"],
                ["Dave Gibbons", null]
            ]);
        }
        assert_eq!(typed, journal, "{table} holds the journal row");
    }
}

/// A new live column must join the pinned key list, or its rows are skipped.
#[tokio::test]
async fn every_live_column_is_accepted_by_the_typed_archive() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_before_target(&mut client, &real_migrations(), i32::MAX).await;

    for source in [
        "issues",
        "threads",
        "events",
        "issue_external_identity_mappings",
        "thread_external_series_mappings",
        "issue_metadata_corrections",
        "issue_read_operation_items",
    ] {
        let accepted: bool = client
            .query_one(
                "SELECT public.reader_history_row_valid($1::text, \
                     (SELECT jsonb_object_agg(column_name, NULL::text) \
                      FROM information_schema.columns \
                      WHERE table_schema = 'public' AND table_name = $1::text))",
                &[&source],
            )
            .await
            .unwrap()
            .get(0);
        assert!(accepted, "{source} has a column the typed archive skips");
    }

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn backfills_every_source_type_and_serves_the_event_view() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    let migrations = real_migrations();
    let (target, sql) = target_sql(&migrations);
    run_before_target(&mut client, &migrations, target).await;
    client.batch_execute(FIXTURE).await.unwrap();
    // #8149 drops the live-column parser. This migration must not need it.
    client
        .batch_execute("DROP FUNCTION public.thread_manual_credits_parse(json)")
        .await
        .unwrap();

    client.batch_execute(&sql).await.unwrap();

    // The archive helper is SECURITY DEFINER for its trigger caller only;
    // default PUBLIC EXECUTE would let application roles forge immutable rows.
    let public_can_archive: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_proc p \
             CROSS JOIN LATERAL aclexplode(COALESCE(p.proacl, acldefault('f', p.proowner))) AS acl \
             WHERE p.oid = 'public.reader_history_archive_typed(bigint,text,text,timestamp with time zone,jsonb)'::regprocedure \
             AND acl.grantee = 0 AND acl.privilege_type = 'EXECUTE')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !public_can_archive,
        "PUBLIC must not execute the archive helper"
    );

    for table in [
        "reader_history_issues",
        "reader_history_threads",
        "reader_history_events_archive",
        "reader_history_issue_mappings",
        "reader_history_series_mappings",
        "reader_history_metadata_corrections",
        "reader_history_read_operation_items",
    ] {
        assert_eq!(count(&client, table).await, 1, "{table} copied one row");
    }
    assert_eq!(count(&client, "reader_history_blocked_thread_ids").await, 2);
    assert_eq!(count(&client, "reader_history_blocked_issue_ids").await, 1);
    assert_eq!(count(&client, "reader_history_manual_credits").await, 3);

    let (journal_row, view_row): (serde_json::Value, serde_json::Value) = {
        let row = client
            .query_one(
                "SELECT r.row_data::text, v.row_data::text FROM public.reader_history_records r \
                 JOIN public.reader_history_events v ON v.history_id = r.id \
                 WHERE r.source_table = 'events' AND r.source_id = 301",
                &[],
            )
            .await
            .unwrap();
        (
            row.get::<_, String>(0).parse().unwrap(),
            row.get::<_, String>(1).parse().unwrap(),
        )
    };
    assert_eq!(view_row, journal_row, "event view rebuilds the exact row");
    assert_typed_rows_equal_journal(&client).await;

    // The trigger writer needs no dropped function either.
    client
        .batch_execute(
            "INSERT INTO public.reader_history_records \
                 (source_table, source_id, operation, reason, row_data) \
             SELECT source_table, 202, operation, reason, row_data \
             FROM public.reader_history_records WHERE source_table = 'threads'; \
             SELECT public.reader_history_archive_typed( \
                 id, source_table, reason, recorded_at, row_data) \
             FROM public.reader_history_records WHERE source_id = 202",
        )
        .await
        .unwrap();
    assert_eq!(count(&client, "reader_history_threads").await, 2);
    assert_eq!(count(&client, "reader_history_manual_credits").await, 6);

    assert_eq!(
        client
            .query_one(
                "SELECT status FROM public.reader_history_issues WHERE history_record_id = \
                 (SELECT id FROM public.reader_history_records WHERE source_table='issues' AND source_id=101)",
                &[],
            )
            .await
            .unwrap()
            .get::<_, String>(0),
        "read"
    );

    // Replaying the top-level copy statements inserts nothing twice. The
    // trigger body contains its own INSERTs (indented, using plpgsql params),
    // so only the column-0 backfill statements are replayed here.
    let inserts: Vec<&str> = sql
        .split("\nINSERT INTO public.")
        .skip(1)
        .filter_map(|part| {
            let end = part.find("DO NOTHING;")?;
            Some(&part[..end + "DO NOTHING;".len()])
        })
        .collect();
    assert_eq!(
        inserts.len(),
        10,
        "expected one top-level set-based copy per archive table"
    );
    for statement in inserts {
        client
            .batch_execute(&format!("INSERT INTO public.{statement}"))
            .await
            .unwrap();
    }
    assert_eq!(count(&client, "reader_history_events_archive").await, 1);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn malformed_rows_abort_before_anything_is_copied() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    let migrations = real_migrations();
    let (target, sql) = target_sql(&migrations);
    run_before_target(&mut client, &migrations, target).await;
    client.batch_execute(FIXTURE).await.unwrap();
    client
        .batch_execute(
            "INSERT INTO public.reader_history_records \
             (source_table, source_id, operation, reason, row_data) \
             VALUES ('issues', 999, 'delete', 'issue_deleted', \
                     '{\"id\":999,\"thread_id\":1,\"issue_number\":\"1\",\"status\":\"weird\"}'::jsonb)",
        )
        .await
        .unwrap();

    let error = client.batch_execute(&sql).await.unwrap_err();
    let text = format!("{error:?}");
    assert!(text.contains("refused"), "{text}");
    let copied: Option<String> = client
        .query_one(
            "SELECT to_regclass('public.reader_history_issues')::text",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, None, "a refused migration copies nothing");

    drop(client);
    db.drop_database().await;
}

/// #7657 step 1: a new archive row leaves the journal's `row_data` NULL
/// (the trigger no longer fills it) while the typed archive copy is written.
#[tokio::test]
async fn new_archive_rows_leave_the_journal_row_data_null() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    let migrations = real_migrations();
    run_before_target(&mut client, &migrations, i32::MAX).await;

    client
        .batch_execute(
            "INSERT INTO public.users (id, username) VALUES (9001, 'row-data-owner'); \
             INSERT INTO public.threads \
               (id, user_id, title, format, issues_remaining, queue_position, status) \
             VALUES (9002, 9001, 'Row data thread', 'Comic', 1, 1, 'active');",
        )
        .await
        .unwrap();

    // Deleting the thread archives it: the trigger writes the journal row
    // without row_data (#7657 step 1) and still copies the typed row.
    client
        .execute("DELETE FROM public.threads WHERE id = 9002", &[])
        .await
        .unwrap();

    let row_data: Option<String> = client
        .query_one(
            "SELECT r.row_data::text FROM public.reader_history_records r \
             WHERE r.source_table = 'threads' AND r.source_id = 9002",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        row_data,
        None,
        "the #7657 step 1 trigger no longer fills row_data"
    );

    let typed_copies: i64 = client
        .query_one(
            "SELECT count(*) FROM public.reader_history_threads t \
             JOIN public.reader_history_records r ON r.id = t.history_record_id \
             WHERE r.source_table = 'threads' AND r.source_id = 9002",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed_copies, 1, "the typed archive row is still written");

    drop(client);
    db.drop_database().await;
}
