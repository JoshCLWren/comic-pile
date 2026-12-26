#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed proof for the typed undo snapshot tables (#7639,
//! U1797824252 and U1797824253).
//!
//! The undo reader now reads `snapshot_thread_states_json` and
//! `snapshot_session_state_json` instead of the stored JSON. These tests
//! hold the rebuilt documents to the documents the writers made as
//! `serde_json::Value`, the exact type the undo code parses into. `Value`
//! equality tells an integer from a float, so a changed number kind fails here.
//!
//! - The insert and update trigger copies every snapshot shape that the
//!   writers make, plus the odd shapes, and the rebuild returns the same
//!   value.
//! - A new-style insert (no JSON columns) copies nothing in the trigger and
//!   once from the writer's `snapshot_state_copy`.
//! - The backfill copies snapshots that exist before the migration.
//! - The backfill stops when a value does not fit the typed tables.
//!
//! The trigger and the JSON columns exist only before the #7656 drop
//! (U1798269779), so every test here runs the migrations before it.
//! `drop_snapshot_json_columns.rs` proves the drop itself.

#[path = "support/comicvine.rs"]
mod comicvine;

use comicvine::Scratch;
use refinery::{Migration, Runner};
use serde_json::Value;
use tokio_postgres::Client;

/// The first #7639 migration. Every earlier migration is the "before" state.
const TABLES: i32 = 1797824252;
/// The #7656 drop of the JSON columns and the trigger these tests prove.
const DROP_JSON: i32 = 1798269779;

const USER: i32 = 7963901;
const THREADS: [i32; 3] = [7963911, 7963912, 7963913];
const ISSUE: i32 = 7963921;

/// One snapshot shape: id, `thread_states` text, `session_state` text.
type Shape = (i32, &'static str, Option<&'static str>);

/// Shapes the two writers make (`issue_service::insert_rating_snapshot`,
/// `issue_mutation::insert_edit_undo_snapshot`). Times use the writer
/// format (`timestamptz::text` in UTC), so they come back as the same text.
const WRITER_SHAPES: [Shape; 3] = [
    (
        7963931,
        r#"{"_version":2,"_queue_changes":{"7963912":5},"_blocked_changes":{"7963913":true},
           "7963911":{"issues_remaining":3,"last_rating":4.5,"total_issues":10,
             "last_activity_at":"2026-12-20 10:00:00.123456+00","next_unread_issue_id":7963921,
             "reading_progress":"in_progress","queue_position_is_manual":false,"queue_position":2,
             "is_blocked":false,"status":"active","uses_issue_tracking":true,
             "issue_changes":[{"id":7963921,"number":"1","issue_number_alias":null,"status":"read",
               "read_at":"2026-12-19 09:00:00+00","position":1,"catalog_issue_id":null}]}}"#,
        Some(
            r#"{"current_die":6,"automatic_die":8,"start_die":6,"manual_die":null,
               "pending_thread_id":7963911,"pending_issue_id":7963921,
               "pending_thread_updated_at":"2026-12-20 09:59:00+00","ended_at":null,
               "snoozed_thread_ids":[7963912,7963913],"bandwidth_version":"manual-1791246351",
               "bandwidth_confidence":0.25,"active_bandwidth":"deep","bandwidth_source":"quiz",
               "predicted_bandwidth":null,"active_intent":null,"intent_confidence":null,
               "intent_source":null,"intent_version":null,"predicted_intent":null}"#,
        ),
    ),
    (
        7963932,
        r#"{"_version":2,"7963911":{"uses_issue_tracking":true,"issue_changes":[],
             "created_issues":[{"id":7963922}],"total_issues":2,"next_unread_issue_id":null,
             "reading_progress":"not_started","issues_remaining":1,"last_rating":null},
           "7963912":{"title":"Edited","format":"Comic","notes":null,"user_id":7963901,
             "created_at":"2026-12-01 08:00:00+00","is_test":false,"last_rating":4}}"#,
        Some(r#"{"bandwidth_version":"v1"}"#),
    ),
    (
        7963933,
        r#"{"_version":2,"7963913":{"issue_states":[{"id":7963921,"issue_number":"1",
             "status":"unread","read_at":null,"position":1,"catalog_issue_id":44}],
           "deleted_issues":[{"id":7963923,"number":"2","position":2,"status":"unread",
             "read_at":null}]}}"#,
        Some(r#"{}"#),
    ),
];

/// Shapes no writer makes today. The copy keeps them in
/// `snapshot_state_extras`, so the rebuild still returns them.
const ODD_SHAPES: [Shape; 4] = [
    (
        7963941,
        r#"{"_version":2,"7963912":{"title":"T","issues_remaining":4,"weird":1e2},
           "x":[1,2],"7963999":{"status":"gone"},"_queue_changes":{"7963999":3}}"#,
        None,
    ),
    (7963942, r#"[1,2]"#, Some("null")),
    (
        7963943,
        r#"{"_version":2,"7963911":{"issue_states":[{"id":7963921},3,null],
             "issues_remaining":"three"}}"#,
        Some(
            r#"{"start_die":4,"pending_thread_id":7963999,"pending_issue_id":7963998,
               "snoozed_thread_ids":[7963912,null,7963999,"x"],"current_die":"six"}"#,
        ),
    ),
    (7963944, r#"{}"#, Some(r#"[]"#)),
];

async fn seed_world(client: &Client) {
    client
        .batch_execute(&format!(
            "INSERT INTO public.users (id, username) VALUES ({USER}, 'undo-tables-owner');
             INSERT INTO public.threads
               (id, user_id, title, format, issues_remaining, queue_position, status, created_at)
             VALUES ({t0}, {USER}, 'One', 'Comic', 3, 1, 'active', NOW()),
                    ({t1}, {USER}, 'Two', 'Comic', 4, 2, 'active', NOW()),
                    ({t2}, {USER}, 'Three', 'Comic', 0, 3, 'active', NOW());
             INSERT INTO public.issues (id, thread_id, issue_number, status, created_at, position)
             VALUES ({ISSUE}, {t0}, '1', 'read', NOW(), 1);",
            t0 = THREADS[0],
            t1 = THREADS[1],
            t2 = THREADS[2],
        ))
        .await
        .unwrap();
}

async fn insert_shapes(client: &Client, shapes: &[Shape]) {
    for (id, thread_states, session_state) in shapes {
        client
            .execute(
                "INSERT INTO public.snapshots
                   (id, user_id, thread_states, session_state, created_at, expires_at,
                    snapshot_kind, schema_version)
                 VALUES ($1, $2, $3::text::json, $4::text::json, NOW(),
                         NOW() + interval '1 day', 'delta', 2)",
                &[id, &USER, thread_states, session_state],
            )
            .await
            .unwrap();
    }
}

fn parse(text: Option<String>) -> Option<Value> {
    text.map(|text| serde_json::from_str(&text).unwrap())
}

/// The rebuilt documents equal the stored ones as `serde_json::Value`.
async fn assert_round_trip(
    client: &Client,
    id: i32,
    expected_thread_states: &str,
    expected_session_state: Option<&str>,
) {
    let row = client
        .query_one(
            "SELECT public.snapshot_thread_states_json(id)::text,
                    public.snapshot_session_state_json(id)::text
             FROM public.snapshots WHERE id = $1",
            &[&id],
        )
        .await
        .unwrap();
    assert_eq!(
        parse(row.get(0)),
        parse(Some(expected_thread_states.to_string())),
        "thread_states rebuild for snapshot {id}"
    );
    assert_eq!(
        parse(row.get(1)),
        parse(expected_session_state.map(str::to_string)),
        "session_state rebuild for snapshot {id}"
    );
}

async fn count(client: &Client, sql: &str, id: i32) -> i64 {
    client.query_one(sql, &[&id]).await.unwrap().get(0)
}

async fn extra(client: &Client, id: i32, document: &str, path: &[&str]) -> (String, String) {
    let path: Vec<String> = path.iter().map(|part| (*part).to_string()).collect();
    let row = client
        .query_one(
            "SELECT value::text, reason FROM public.snapshot_state_extras
             WHERE snapshot_id = $1 AND document = $2 AND path = $3",
            &[&id, &document, &path],
        )
        .await
        .unwrap_or_else(|error| panic!("no extras row {id} {document} {path:?}: {error:?}"));
    (row.get(0), row.get(1))
}

#[tokio::test]
async fn the_trigger_copies_every_shape_and_the_rebuild_returns_it() {
    let db = before_drop().await;
    let client = db.client().await;
    client.batch_execute("SET TimeZone = 'UTC'").await.unwrap();
    seed_world(&client).await;
    insert_shapes(&client, &WRITER_SHAPES).await;
    insert_shapes(&client, &ODD_SHAPES).await;

    // An old-style insert (both JSON columns present) is copied exactly once
    // by the trigger.
    for (id, _, _) in WRITER_SHAPES.iter().chain(ODD_SHAPES.iter()) {
        assert_eq!(
            count(
                &client,
                "SELECT count(*) FROM public.snapshot_sessions WHERE snapshot_id = $1",
                *id,
            )
            .await,
            1,
            "snapshot {id} has exactly one typed copy"
        );
    }

    for (id, thread_states, session_state) in WRITER_SHAPES.iter().chain(ODD_SHAPES.iter()) {
        assert_round_trip(&client, *id, thread_states, *session_state).await;
    }

    // Writer shapes land in typed rows, with no extras except JSON nulls.
    let typed_threads = count(
        &client,
        "SELECT count(*) FROM public.snapshot_thread_states WHERE snapshot_id = $1",
        7963932,
    )
    .await;
    assert_eq!(typed_threads, 2);
    let writer_extras: i64 = client
        .query_one(
            "SELECT count(*) FROM public.snapshot_state_extras
             WHERE snapshot_id = ANY($1) AND reason <> 'null'",
            &[&vec![7963931, 7963932, 7963933]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(writer_extras, 0, "writer shapes must fit the typed tables");
    let version: Option<String> = client
        .query_one(
            "SELECT bandwidth_version FROM public.snapshot_sessions WHERE snapshot_id = $1",
            &[&7963931],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(version.as_deref(), Some("manual-1791246351"));

    // Odd values keep their exact text and say why they are extras.
    assert_eq!(
        extra(&client, 7963941, "thread_states", &["7963912", "weird"]).await,
        ("1e2".to_string(), "unparsed".to_string())
    );
    assert_eq!(
        extra(&client, 7963941, "thread_states", &["7963999"])
            .await
            .1,
        "dangling"
    );
    assert_eq!(
        extra(
            &client,
            7963941,
            "thread_states",
            &["_queue_changes", "7963999"]
        )
        .await
        .1,
        "dangling"
    );
    assert_eq!(
        extra(&client, 7963943, "session_state", &["pending_thread_id"])
            .await
            .1,
        "dangling"
    );
    assert_eq!(
        extra(&client, 7963943, "session_state", &["current_die"]).await,
        ("\"six\"".to_string(), "unparsed".to_string())
    );
    assert_eq!(
        extra(&client, 7963942, "thread_states", &[]).await,
        ("[1,2]".to_string(), "unparsed".to_string())
    );

    // An update to the JSON copies again, and a delete cascades.
    client
        .execute(
            "UPDATE public.snapshots SET thread_states = $2::text::json,
                    session_state = NULL WHERE id = $1",
            &[&7963931, &WRITER_SHAPES[2].1],
        )
        .await
        .unwrap();
    assert_round_trip(&client, 7963931, WRITER_SHAPES[2].1, None).await;
    client
        .execute("DELETE FROM public.snapshots WHERE id = $1", &[&7963931])
        .await
        .unwrap();
    for table in [
        "snapshot_sessions",
        "snapshot_thread_states",
        "snapshot_issue_states",
        "snapshot_state_extras",
    ] {
        let left = count(
            &client,
            &format!("SELECT count(*) FROM public.{table} WHERE snapshot_id = $1"),
            7963931,
        )
        .await;
        assert_eq!(left, 0, "{table} rows must cascade with the snapshot");
    }

    db.drop_database().await;
}

/// #7656: a new-style insert stores no JSON document, the guarded trigger
/// copies nothing, and the writer's own `snapshot_state_copy` fills the typed
/// tables exactly once.
#[tokio::test]
async fn a_new_style_insert_copies_once_from_the_writer() {
    let db = before_drop().await;
    let client = db.client().await;
    client.batch_execute("SET TimeZone = 'UTC'").await.unwrap();
    seed_world(&client).await;
    let (id, thread_states, session_state) = WRITER_SHAPES[0];

    client
        .execute(
            "INSERT INTO public.snapshots
               (id, user_id, created_at, expires_at, snapshot_kind, schema_version)
             VALUES ($1, $2, NOW(), NOW() + interval '1 day', 'delta', 2)",
            &[&id, &USER],
        )
        .await
        .unwrap();
    assert_eq!(
        count(
            &client,
            "SELECT count(*) FROM public.snapshot_sessions WHERE snapshot_id = $1",
            id,
        )
        .await,
        0,
        "the trigger skips an insert with no JSON document"
    );

    client
        .execute(
            "SELECT public.snapshot_state_copy($1, $2::text::json, $3::text::json)",
            &[&id, &thread_states, &session_state],
        )
        .await
        .unwrap();
    assert_eq!(
        count(
            &client,
            "SELECT count(*) FROM public.snapshot_sessions WHERE snapshot_id = $1",
            id,
        )
        .await,
        1,
        "the writer copies exactly once"
    );
    assert_round_trip(&client, id, thread_states, session_state).await;

    db.drop_database().await;
}

/// Every migration before the #7656 drop, in version order.
fn all_migrations() -> Vec<Migration> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut migrations: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem.split_once("__").unwrap();
            let version: i32 = prefix.get(1..).unwrap().parse().unwrap();
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    migrations.sort_by_key(|(version, _, _)| *version);
    migrations
        .iter()
        .filter(|(version, _, _)| *version < DROP_JSON)
        .map(|(_, name, sql)| Migration::unapplied(name, sql).unwrap())
        .collect()
}

/// A database with every migration before the #7656 drop.
async fn before_drop() -> Scratch {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    let mut runner = Runner::new(&all_migrations());
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    db
}

/// A database at the state just before #7639, seeded with `shapes`, then
/// upgraded with every migration. Returns the database and the run result.
async fn upgrade_with(shapes: &[Shape]) -> (Scratch, Client, Result<(), String>) {
    let all = all_migrations();
    let prior: Vec<Migration> = all
        .iter()
        .filter(|migration| migration.version() < TABLES)
        .cloned()
        .collect();
    let db = Scratch::create().await;
    let mut client = db.client().await;
    let mut runner = Runner::new(&prior);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    seed_world(&client).await;
    insert_shapes(&client, shapes).await;

    let mut runner = Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let result = runner
        .run_async(&mut client)
        .await
        .map(|_| ())
        .map_err(|error| format!("{error:?}"));
    client.batch_execute("RESET ALL").await.unwrap();
    client.batch_execute("SET TimeZone = 'UTC'").await.unwrap();
    (db, client, result)
}

#[tokio::test]
async fn the_backfill_copies_snapshots_that_exist_before_the_migration() {
    let (db, client, result) = upgrade_with(&WRITER_SHAPES).await;
    result.unwrap();
    let copied: i64 = client
        .query_one("SELECT count(*) FROM public.snapshot_sessions", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, WRITER_SHAPES.len() as i64);
    for (id, thread_states, session_state) in WRITER_SHAPES {
        assert_round_trip(&client, id, thread_states, session_state).await;
    }
    db.drop_database().await;
}

#[tokio::test]
async fn the_backfill_stops_when_a_value_does_not_fit() {
    let (db, client, result) = upgrade_with(&ODD_SHAPES[2..3]).await;
    let error = result.expect_err("an unparsed value must stop the backfill");
    assert!(
        error.contains("values do not fit the typed tables")
            && error.contains("session_state current_die: 1"),
        "the error names the document and key: {error}"
    );
    let tables: bool = client
        .query_one(
            "SELECT to_regclass('public.snapshot_sessions') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let applied: i64 = client
        .query_one(
            "SELECT count(*) FROM public.refinery_schema_history WHERE version > $1",
            &[&TABLES],
        )
        .await
        .unwrap()
        .get(0);
    assert!(tables, "the tables migration applies on its own");
    assert_eq!(applied, 0, "the failed read-path migration is not recorded");
    db.drop_database().await;
}
