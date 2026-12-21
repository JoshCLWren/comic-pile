#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed proof for the typed global reading list snapshot tables
//! (#7651, U1797826685 and U1797826686).
//!
//! The reconciliation reader now reads `global_cbl_identity_sequence_json`,
//! `global_cbl_personal_state_json` and `global_cbl_migration_snapshot_json`
//! instead of the stored JSON. These tests hold the rebuilt text to the
//! stored `jsonb` text, so a changed key, value kind or number form fails.
//!
//! - The insert triggers copy every snapshot shape that the writers make,
//!   and the rebuild returns the same document.
//! - The copy stops on a snapshot that does not fit the typed tables.
//! - The backfill copies snapshots that exist before the migration.
//! - The backfill stops on a snapshot that does not fit.

#[path = "support/comicvine.rs"]
mod comicvine;

use comicvine::Scratch;
use refinery::{Migration, Runner};
use tokio_postgres::Client;

/// The first #7651 migration. Every earlier migration is the "before" state.
const TABLES: i32 = 1797826685;
/// The #7651 copy migration (triggers and backfill).
const COPY: i32 = 1797826686;

const USER: i32 = 7651001;
const DEFINITION: i32 = 7651021;
/// Lists and adoptions share the slot number: list `7651010 + n`,
/// adoption `7651030 + n`, personal snapshot `7651040 + n`.
const SLOTS: [i32; 6] = [1, 2, 3, 4, 5, 6];

/// Personal snapshot shapes: definition_identity_sequence, personal_state_json.
type PersonalShape = (&'static str, &'static str);

/// V17 backfill shape (JSON timestamp read_at) and the live loader shape
/// (`timestamptz::text` read_at, as the reconciliation tests insert it).
const PERSONAL_SHAPES: [PersonalShape; 3] = [
    (
        r#"[{"position":0,"external_issue_identity_id":5,"issue_id":7,"identity_key":"identity:5",
             "is_checkpoint":true,"checkpoint_target_issue_ids":[3,2],"gate":"after_previous"},
            {"position":1,"external_issue_identity_id":null,"issue_id":9,"identity_key":"issue:9",
             "is_checkpoint":false,"checkpoint_target_issue_ids":[],"gate":"hold"}]"#,
        r#"[{"identity_key":"identity:5","external_issue_identity_id":5,"mapped_issue_id":7,
             "read_marker":{"read":true,"read_at":"2026-01-02T03:04:05.5+00:00","issue_id":7},
             "rating":4.5,"queue":{"thread_id":9,"membership":"active","position":2},
             "dependencies":[11,10],"exclusion":{"excluded":false,"exclusion_id":null},
             "effective_eligibility":"read"},
            {"identity_key":"issue:9","external_issue_identity_id":null,"mapped_issue_id":null,
             "read_marker":{"read":false,"read_at":null,"issue_id":null},"rating":null,
             "queue":{"thread_id":null,"membership":"absent","position":null},
             "dependencies":[],"exclusion":{"excluded":false,"exclusion_id":null},
             "effective_eligibility":"no_issue"}]"#,
    ),
    (
        r#"[{"position":0,"identity_key":"position:0","external_issue_identity_id":null,
             "issue_id":null,"is_checkpoint":false,"checkpoint_target_issue_ids":[],"gate":"none"}]"#,
        r#"[{"identity_key":"position:0","external_issue_identity_id":null,"mapped_issue_id":8,
             "read_marker":{"read":true,"read_at":"2026-01-02 00:00:00.123456+00","issue_id":8},
             "rating":5.0,"queue":{"thread_id":12,"membership":"completed","position":null},
             "dependencies":[4],"exclusion":{"excluded":true,"exclusion_id":44},
             "effective_eligibility":"excluded"},
            {"identity_key":"position:0","external_issue_identity_id":null,"mapped_issue_id":13,
             "read_marker":{"read":false,"read_at":null,"issue_id":13},"rating":3,
             "queue":{"thread_id":14,"membership":"active","position":1},
             "dependencies":[],"exclusion":{"excluded":false,"exclusion_id":null},
             "effective_eligibility":"blocked_dependency"}]"#,
    ),
    ("[]", "[]"),
];

/// V13 shape, the reconciliation test shape and an empty unordered list.
const MIGRATION_SHAPES: [&str; 3] = [
    r#"{"custom_cbl_list_id":7651011,"user_id":7651001,"name":"First","description":null,
        "mode":"strict","source_cbl_source_list_id":null,"source_revision_sha":null,
        "source_content_hash":null,
        "entries":[{"position":0,"issue_id":7,"is_checkpoint":true,
                    "checkpoint_target_issue_ids":[6,5],"gate":"after_previous"},
                   {"position":1,"issue_id":null,"is_checkpoint":false,
                    "checkpoint_target_issue_ids":[],"gate":"none"}]}"#,
    r#"{"custom_cbl_list_id":7651012,"user_id":7651001,"name":"Shared Source Event",
        "description":"source backed","mode":"loose","source_cbl_source_list_id":9201,
        "source_revision_sha":"rev-global","source_content_hash":"hash-global",
        "entries":[{"position":0,"issue_id":7101,"is_checkpoint":false,
                    "checkpoint_target_issue_ids":[],"gate":"hold"}]}"#,
    r#"{"custom_cbl_list_id":7651013,"user_id":7651001,"name":"Third","description":"",
        "mode":"unordered","source_cbl_source_list_id":null,"source_revision_sha":null,
        "source_content_hash":null,"entries":[]}"#,
];

async fn seed_world(client: &Client) {
    client
        .batch_execute(&format!(
            "INSERT INTO public.users (id, username) VALUES ({USER}, 'global-cbl-tables-owner');
             INSERT INTO public.global_cbl_definitions (id, definition_key, name, authority_user_id)
             VALUES ({DEFINITION}, 'global-cbl-tables', 'Shared', {USER});"
        ))
        .await
        .unwrap();
    for slot in SLOTS {
        client
            .batch_execute(&format!(
                "INSERT INTO public.custom_cbl_lists (id, user_id, name, created_at, updated_at)
                 VALUES ({list}, {USER}, 'List {slot}', NOW(), NOW());
                 INSERT INTO public.global_cbl_definition_adoptions
                   (id, definition_id, user_id, custom_cbl_list_id)
                 VALUES ({adoption}, {DEFINITION}, {USER}, {list});",
                list = 7651010 + slot,
                adoption = 7651030 + slot,
            ))
            .await
            .unwrap();
    }
}

async fn insert_personal(
    client: &Client,
    slot: i32,
    (sequence, state): PersonalShape,
) -> Result<u64, String> {
    client
        .execute(
            "INSERT INTO public.global_cbl_personal_state_snapshots
               (id, definition_id, adoption_id, user_id, custom_cbl_list_id, definition_key,
                definition_identity_sequence, personal_state_json)
             VALUES ($1, $2, $3, $4, $5, 'global-cbl-tables', $6::text::jsonb, $7::text::jsonb)",
            &[
                &(7651040 + slot),
                &DEFINITION,
                &(7651030 + slot),
                &USER,
                &(7651010 + slot),
                &sequence,
                &state,
            ],
        )
        .await
        .map_err(|error| {
            error
                .as_db_error()
                .map_or_else(|| format!("{error:?}"), |db| db.message().to_string())
        })
}

async fn insert_migration(client: &Client, slot: i32, document: &str) -> Result<u64, String> {
    client
        .execute(
            "INSERT INTO public.global_cbl_migration_snapshots
               (id, custom_cbl_list_id, user_id, definition_key, snapshot_json)
             VALUES ($1, $2, $3, 'global-cbl-tables', $4::text::jsonb)",
            &[&(7651050 + slot), &(7651010 + slot), &USER, &document],
        )
        .await
        .map_err(|error| {
            error
                .as_db_error()
                .map_or_else(|| format!("{error:?}"), |db| db.message().to_string())
        })
}

async fn insert_good_shapes(client: &Client) {
    for (slot, shape) in SLOTS.iter().zip(PERSONAL_SHAPES) {
        insert_personal(client, *slot, shape).await.unwrap();
    }
    for (slot, document) in SLOTS.iter().zip(MIGRATION_SHAPES) {
        insert_migration(client, *slot, document).await.unwrap();
    }
}

/// Holds every rebuilt document to the stored `jsonb` text.
async fn assert_round_trips(client: &Client) {
    let personal = client
        .query(
            "SELECT id, definition_identity_sequence::text, personal_state_json::text,
                    public.global_cbl_identity_sequence_json(id)::text,
                    public.global_cbl_personal_state_json(id)::text
             FROM public.global_cbl_personal_state_snapshots ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(personal.len(), PERSONAL_SHAPES.len());
    for row in personal {
        let id: i32 = row.get(0);
        let stored_sequence: String = row.get(1);
        let stored_state: String = row.get(2);
        assert_eq!(
            row.get::<_, Option<String>>(3),
            Some(stored_sequence),
            "sequence {id}"
        );
        assert_eq!(
            row.get::<_, Option<String>>(4),
            Some(stored_state),
            "state {id}"
        );
    }
    let migration = client
        .query(
            "SELECT id, snapshot_json::text, public.global_cbl_migration_snapshot_json(id)::text
             FROM public.global_cbl_migration_snapshots ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(migration.len(), MIGRATION_SHAPES.len());
    for row in migration {
        let id: i32 = row.get(0);
        let stored: String = row.get(1);
        assert_eq!(
            row.get::<_, Option<String>>(2),
            Some(stored),
            "migration {id}"
        );
    }
}

async fn count(client: &Client, table: &str) -> i64 {
    client
        .query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
        .await
        .unwrap()
        .get(0)
}

async fn assert_typed_counts(client: &Client) {
    assert_eq!(
        count(client, "global_cbl_personal_snapshot_copies").await,
        3
    );
    assert_eq!(
        count(client, "global_cbl_personal_snapshot_sequence_entries").await,
        3
    );
    assert_eq!(
        count(client, "global_cbl_personal_snapshot_sequence_targets").await,
        2
    );
    assert_eq!(
        count(client, "global_cbl_personal_snapshot_states").await,
        4
    );
    assert_eq!(
        count(client, "global_cbl_personal_snapshot_state_dependencies").await,
        3
    );
    assert_eq!(
        count(client, "global_cbl_migration_snapshot_fields").await,
        3
    );
    assert_eq!(
        count(client, "global_cbl_migration_snapshot_entries").await,
        3
    );
    assert_eq!(
        count(client, "global_cbl_migration_snapshot_entry_targets").await,
        2
    );
}

#[tokio::test]
async fn the_triggers_copy_every_shape_and_the_rebuild_returns_it() {
    let db = Scratch::create_migrated().await;
    let client = db.client().await;
    seed_world(&client).await;
    insert_good_shapes(&client).await;

    assert_round_trips(&client).await;
    assert_typed_counts(&client).await;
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
        "DELETE FROM public.global_cbl_migration_snapshot_entry_targets",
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
        2
    );
    assert_eq!(
        count(&client, "global_cbl_migration_snapshot_entries").await,
        1
    );
    assert_eq!(
        count(&client, "global_cbl_migration_snapshot_entry_targets").await,
        0
    );

    db.drop_database().await;
}

#[tokio::test]
async fn the_copy_stops_on_a_snapshot_that_does_not_fit() {
    let db = Scratch::create_migrated().await;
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
    let cases: [(PersonalShape, &str); 3] = [
        (
            extra_key,
            "personal_state_json does not fit the typed tables",
        ),
        (
            utc_z,
            "ck_global_cbl_personal_snapshot_states_read_at_style",
        ),
        (not_arrays, "must be arrays"),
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
    let cases = [
        (string_user, "snapshot_json does not fit the typed tables"),
        (
            no_description,
            "snapshot_json does not fit the typed tables",
        ),
        (odd_gate, "ck_global_cbl_migration_snapshot_entries_gate"),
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
    assert_round_trips(&client).await;
    assert_typed_counts(&client).await;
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
