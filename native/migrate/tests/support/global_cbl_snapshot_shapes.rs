#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Shapes and assertions for global_cbl_snapshot_tables.rs.

use tokio_postgres::Client;

pub const USER: i32 = 7651001;
pub const DEFINITION: i32 = 7651021;
/// Lists and adoptions share the slot number: list `7651010 + n`,
/// adoption `7651030 + n`, personal snapshot `7651040 + n`.
pub const SLOTS: [i32; 6] = [1, 2, 3, 4, 5, 6];

/// Personal snapshot shapes: definition_identity_sequence, personal_state_json.
pub type PersonalShape = (&'static str, &'static str);

/// V17 backfill shape (JSON timestamp read_at) and the live loader shape
/// (`timestamptz::text` read_at, as the reconciliation tests insert it).
pub const PERSONAL_SHAPES: [PersonalShape; 3] = [
    (
        r#"[{"position":0,"external_issue_identity_id":5,"issue_id":7,"identity_key":"identity:5",
             "is_checkpoint":false,"checkpoint_target_issue_ids":[],"gate":"after_previous"},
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
pub const MIGRATION_SHAPES: [&str; 3] = [
    r#"{"custom_cbl_list_id":7651011,"user_id":7651001,"name":"First","description":null,
        "mode":"strict","source_cbl_source_list_id":null,"source_revision_sha":null,
        "source_content_hash":null,
        "entries":[{"position":0,"issue_id":7,"is_checkpoint":false,
                    "checkpoint_target_issue_ids":[],"gate":"after_previous"},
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

/// Shapes a post-#7596 writer makes: no checkpoint keys at all.
pub const NEW_PERSONAL_SHAPE: PersonalShape = (
    r#"[{"position":0,"identity_key":"issue:9","external_issue_identity_id":null,
         "issue_id":9,"gate":"hold"}]"#,
    "[]",
);
pub const NEW_MIGRATION_SHAPE: &str = r#"{"custom_cbl_list_id":7651014,"user_id":7651001,
    "name":"Fourth","description":null,"mode":"strict",
    "source_cbl_source_list_id":null,"source_revision_sha":null,
    "source_content_hash":null,
    "entries":[{"position":0,"issue_id":7101,"gate":"hold"}]}"#;

pub async fn seed_world(client: &Client) {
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

pub async fn insert_personal(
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

pub async fn insert_migration(client: &Client, slot: i32, document: &str) -> Result<u64, String> {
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

pub async fn insert_good_shapes(client: &Client) {
    insert_shapes(client, false).await;
}

/// The old shapes, plus (for the trigger test, where every migration has
/// applied) one post-#7596 shape of each kind with no checkpoint keys.
pub async fn insert_shapes(client: &Client, include_new: bool) {
    for (slot, shape) in SLOTS.iter().zip(PERSONAL_SHAPES) {
        insert_personal(client, *slot, shape).await.unwrap();
    }
    for (slot, document) in SLOTS.iter().zip(MIGRATION_SHAPES) {
        insert_migration(client, *slot, document).await.unwrap();
    }
    if include_new {
        insert_personal(client, 4, NEW_PERSONAL_SHAPE)
            .await
            .unwrap();
        insert_migration(client, 4, NEW_MIGRATION_SHAPE)
            .await
            .unwrap();
    }
}

/// Holds every rebuilt document to the stored `jsonb` text with the
/// retired checkpoint keys removed.
pub async fn assert_round_trips(client: &Client, expected: usize) {
    let personal = client
        .query(
            "SELECT id,
                    (SELECT COALESCE(jsonb_agg(
                                e - 'is_checkpoint' - 'checkpoint_target_issue_ids'
                                ORDER BY ord), '[]'::jsonb)
                     FROM jsonb_array_elements(definition_identity_sequence)
                         WITH ORDINALITY AS t(e, ord))::text,
                    personal_state_json::text,
                    public.global_cbl_identity_sequence_json(id)::text,
                    public.global_cbl_personal_state_json(id)::text
             FROM public.global_cbl_personal_state_snapshots ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(personal.len(), expected);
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
            "SELECT id,
                    jsonb_set(snapshot_json, '{entries}', COALESCE((
                        SELECT jsonb_agg(
                                   e - 'is_checkpoint' - 'checkpoint_target_issue_ids'
                                   ORDER BY ord)
                        FROM jsonb_array_elements(snapshot_json -> 'entries')
                            WITH ORDINALITY AS t(e, ord)), '[]'::jsonb))::text,
                    public.global_cbl_migration_snapshot_json(id)::text
             FROM public.global_cbl_migration_snapshots ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(migration.len(), expected);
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

pub async fn count(client: &Client, table: &str) -> i64 {
    client
        .query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
        .await
        .unwrap()
        .get(0)
}

pub async fn assert_typed_counts(client: &Client, extra: i64) {
    assert_eq!(
        count(client, "global_cbl_personal_snapshot_copies").await,
        3 + extra
    );
    assert_eq!(
        count(client, "global_cbl_personal_snapshot_sequence_entries").await,
        3 + extra
    );
    assert_eq!(
        count(client, "global_cbl_personal_snapshot_sequence_targets").await,
        0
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
        3 + extra
    );
    assert_eq!(
        count(client, "global_cbl_migration_snapshot_entries").await,
        3 + extra
    );
    assert_eq!(
        count(client, "global_cbl_migration_snapshot_entry_targets").await,
        0
    );
}
