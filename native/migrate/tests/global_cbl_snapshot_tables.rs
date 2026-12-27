#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed proof for the typed global reading list snapshot tables
//! (#7651, U1797826685 and U1797826686).
//!
//! The reconciliation reader now reads `global_cbl_identity_sequence_json`,
//! `global_cbl_personal_state_json` and `global_cbl_migration_snapshot_json`
//! instead of the stored JSON. These tests hold the rebuilt text to the
//! stored `jsonb` text, so a changed key, value kind or number form fails.
//! Since #7596 the rebuilt documents carry no checkpoint fields: a stored
//! copy with the old false/empty keys still matches once those keys are
//! removed, a new copy without the keys matches as stored, and a copy with
//! a real checkpoint value is refused instead of silently losing it.
//!
//! - The insert triggers copy every snapshot shape that the writers make,
//!   and the rebuild returns the same document.
//! - The copy stops on a snapshot that does not fit the typed tables.
//! - The backfill copies snapshots that exist before the migration.
//! - The backfill stops on a snapshot that does not fit.

#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/global_cbl_snapshot_shapes.rs"]
mod shapes;

use comicvine::Scratch;
use refinery::{Migration, Runner};
use shapes::*;
use tokio_postgres::Client;

/// The first #7651 migration. Every earlier migration is the "before" state.
const TABLES: i32 = 1797826685;
/// The #7651 copy migration (triggers and backfill).
const COPY: i32 = 1797826686;
/// #7661 drops the JSON columns that these tests write and compare, so every
/// run in this file stops before it.
const DROP_JSON: i32 = 1798317672;

async fn before_json_drop() -> Scratch {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    let migrations = all_migrations();
    let mut runner = Runner::new(&migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    db
}

#[tokio::test]
async fn the_triggers_copy_every_shape_and_the_rebuild_returns_it() {
    let db = before_json_drop().await;
    let client = db.client().await;
    seed_world(&client).await;
    insert_shapes(&client, true).await;

    assert_round_trips(&client, PERSONAL_SHAPES.len() + 1).await;
    assert_typed_counts(&client, 1).await;
    let styles: Vec<Option<String>> = client
        .query(
            "SELECT read_at_style::text FROM public.global_cbl_personal_snapshot_states
             ORDER BY snapshot_id, ordinal",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        styles,
        vec![Some("iso".into()), None, Some("pg".into()), None],
        "each read_at keeps its text form"
    );

    // The typed rows are insert-only.
    for statement in [
        "UPDATE public.global_cbl_personal_snapshot_states SET rating = 1",
        "DELETE FROM public.global_cbl_migration_snapshot_entries",
    ] {
        let error = client
            .execute(statement, &[])
            .await
            .expect_err("a direct change to a typed row must stop");
        let message = error.as_db_error().unwrap().message().to_string();
        assert!(
            message.contains("rows are insert-only"),
            "{statement}: {message}"
        );
    }

    // A deleted migration snapshot takes its typed rows with it.
    client
        .execute(
            "DELETE FROM public.global_cbl_migration_snapshots WHERE id = $1",
            &[&7651051],
        )
        .await
        .unwrap();
    assert_eq!(
        count(&client, "global_cbl_migration_snapshot_fields").await,
        3
    );
    assert_eq!(
        count(&client, "global_cbl_migration_snapshot_entries").await,
        2
    );
    assert_eq!(
        count(&client, "global_cbl_migration_snapshot_entry_targets").await,
        0
    );

    db.drop_database().await;
}

#[tokio::test]
async fn the_copy_stops_on_a_snapshot_that_does_not_fit() {
    let db = before_json_drop().await;
    let client = db.client().await;
    seed_world(&client).await;

    let extra_key = (
        "[]",
        r#"[{"identity_key":"x","external_issue_identity_id":null,"mapped_issue_id":null,
             "read_marker":{"read":false,"read_at":null,"issue_id":null},"rating":null,
             "queue":{"thread_id":null,"membership":"absent","position":null},
             "dependencies":[],"exclusion":{"excluded":false,"exclusion_id":null},
             "effective_eligibility":"no_issue","note":"extra"}]"#,
    );
    let utc_z = (
        "[]",
        r#"[{"identity_key":"x","external_issue_identity_id":null,"mapped_issue_id":1,
             "read_marker":{"read":true,"read_at":"2026-01-02T03:04:05Z","issue_id":1},
             "rating":null,"queue":{"thread_id":null,"membership":"absent","position":null},
             "dependencies":[],"exclusion":{"excluded":false,"exclusion_id":null},
             "effective_eligibility":"read"}]"#,
    );
    let not_arrays = (r#"{"position":0}"#, "[]");
    let checkpoint_value = (
        r#"[{"position":0,"identity_key":"x","external_issue_identity_id":null,
             "issue_id":7,"is_checkpoint":true,"checkpoint_target_issue_ids":[],
             "gate":"none"}]"#,
        "[]",
    );
    let cases: [(PersonalShape, &str); 4] = [
        (
            extra_key,
            "personal_state_json does not fit the typed tables",
        ),
        (
            utc_z,
            "ck_global_cbl_personal_snapshot_states_read_at_style",
        ),
        (not_arrays, "must be arrays"),
        (
            checkpoint_value,
            "checkpoint values are retired and must be empty",
        ),
    ];
    for (shape, expected) in cases {
        let error = insert_personal(&client, 4, shape)
            .await
            .expect_err("an odd personal snapshot must not insert");
        assert!(error.contains(expected), "{expected}: {error}");
    }

    let string_user = MIGRATION_SHAPES[2].replace(r#""user_id":7651001"#, r#""user_id":"7651001""#);
    let no_description = MIGRATION_SHAPES[2].replace(r#""description":"","#, "");
    let odd_gate = MIGRATION_SHAPES[1].replace(r#""gate":"hold""#, r#""gate":"later""#);
    let checkpoint_targets = MIGRATION_SHAPES[0].replace(
        r#""checkpoint_target_issue_ids":[]"#,
        r#""checkpoint_target_issue_ids":[6]"#,
    );
    let cases = [
        (string_user, "snapshot_json does not fit the typed tables"),
        (
            no_description,
            "snapshot_json does not fit the typed tables",
        ),
        (odd_gate, "ck_global_cbl_migration_snapshot_entries_gate"),
        (
            checkpoint_targets,
            "checkpoint values are retired and must be empty",
        ),
    ];
    for (document, expected) in cases {
        let error = insert_migration(&client, 4, &document)
            .await
            .expect_err("an odd migration snapshot must not insert");
        assert!(error.contains(expected), "{expected}: {error}");
    }

    assert_eq!(
        count(&client, "global_cbl_personal_state_snapshots").await,
        0
    );
    assert_eq!(count(&client, "global_cbl_migration_snapshots").await, 0);
    assert_eq!(
        count(&client, "global_cbl_personal_snapshot_copies").await,
        0
    );
    assert_eq!(
        count(&client, "global_cbl_migration_snapshot_fields").await,
        0
    );

    db.drop_database().await;
}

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
        .filter(|(version, _, _)| *version < DROP_JSON)
        .collect();
    migrations.sort_by_key(|(version, _, _)| *version);
    migrations
        .iter()
        .map(|(_, name, sql)| Migration::unapplied(name, sql).unwrap())
        .collect()
}

/// Migrates to the state before #7651, seeds snapshots with `seed`, then
/// runs every migration. Returns the runner result.
async fn upgrade_with(seed: impl AsyncFnOnce(&Client)) -> (Scratch, Client, Result<(), String>) {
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
    seed(&client).await;
    let mut runner = Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let result = runner
        .run_async(&mut client)
        .await
        .map(|_| ())
        .map_err(|error| format!("{error:?}"));
    client.batch_execute("RESET ALL").await.unwrap();
    (db, client, result)
}

#[tokio::test]
async fn the_backfill_copies_snapshots_that_exist_before_the_migration() {
    let (db, client, result) = upgrade_with(insert_good_shapes).await;
    result.unwrap();
    assert_round_trips(&client, PERSONAL_SHAPES.len()).await;
    assert_typed_counts(&client, 0).await;
    db.drop_database().await;
}

#[tokio::test]
async fn the_backfill_stops_on_a_snapshot_that_does_not_fit() {
    let (db, client, result) = upgrade_with(async |client: &Client| {
        let shape = (
            r#"[{"position":0,"identity_key":"x","external_issue_identity_id":null,
                 "issue_id":"7","is_checkpoint":false,"checkpoint_target_issue_ids":[],
                 "gate":"none"}]"#,
            "[]",
        );
        insert_personal(client, 1, shape).await.unwrap();
    })
    .await;
    let error = result.expect_err("a snapshot that does not fit must stop the backfill");
    assert!(
        error.contains("global CBL personal snapshot 7651041")
            && error.contains("definition_identity_sequence does not fit the typed tables"),
        "the error names the snapshot and the document: {error}"
    );
    let applied: Vec<i32> = client
        .query(
            "SELECT version FROM public.refinery_schema_history WHERE version >= $1 ORDER BY 1",
            &[&TABLES],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert!(
        applied.contains(&TABLES) && !applied.contains(&COPY),
        "the tables migration applies on its own, the copy is not recorded: {applied:?}"
    );
    db.drop_database().await;
}
