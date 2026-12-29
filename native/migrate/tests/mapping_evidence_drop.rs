#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed proof for the #7658 drop of the five mapping `evidence_json`
//! columns (`U1798344370__drop_mapping_evidence_json_columns.sql`).
//!
//! - A pre-drop seed with every documented normalization (digit string ids,
//!   `method` merged into `match_method`, empty confirmation arrays, repair
//!   notes, nulls, conflict facts, non-object documents) drops cleanly and
//!   keeps its typed values.
//! - New-style inserts plus direct typed evidence sync still work after the
//!   drop and the five dual-write triggers are gone.
//! - Missing or mutated typed values for each of the five source tables make
//!   the drop refuse and leave every column in place.

#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/mapping_evidence_conflict_support.rs"]
#[allow(dead_code)]
mod conflict_support;
#[path = "support/migration_files.rs"]
mod migration_files;
#[path = "support/mapping_evidence_series.rs"]
#[allow(dead_code)]
mod series_support;

use comicvine::Scratch;
use migration_files::all_migrations;
use refinery::{Migration, Runner};
use serde_json::{json, Value};
use tokio_postgres::Client;

const DROP_VERSION: i32 = 1798344370;
const ISSUE_MAPPING: i32 = 96490;
const ISSUE_MAPPING_NON_OBJECT: i32 = 96491;
const GLOBAL_ISSUE: i32 = 96495;
const GLOBAL_SERIES: i32 = 96498;
const CONFLICT: i32 = 96499;
const UNRESOLVED: i32 = 8800400;

fn before_drop() -> Vec<Migration> {
    all_migrations()
        .into_iter()
        .filter(|migration| migration.version() < DROP_VERSION)
        .collect()
}

async fn try_run(client: &mut Client, migrations: &[Migration]) -> Result<(), String> {
    client.batch_execute("SET search_path = ''").await.unwrap();
    let mut runner = Runner::new(migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    let result = runner
        .run_async(client)
        .await
        .map(|_| ())
        .map_err(|error| format!("{error:?}"));
    client.batch_execute("RESET ALL").await.unwrap();
    result
}

async fn run(client: &mut Client, migrations: &[Migration]) {
    try_run(client, migrations).await.unwrap();
}

/// Seeds rows in all five tables while the dual-write triggers still exist.
async fn seed_before_drop(client: &Client) {
    client.batch_execute(series_support::SEED).await.unwrap();
    client.batch_execute(conflict_support::SEED).await.unwrap();
    client
        .batch_execute(
            "INSERT INTO public.external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (976499, 'comicvine', 'issue', '5000-499', '{}'::json, NOW(), NOW()),
                    (976498, 'comicvine', 'series', '5000-498', '{}'::json, NOW(), NOW()),
                    (976497, 'comicvine', 'issue', '5000-497', '{}'::json, NOW(), NOW()),
                    (976496, 'comicvine', 'issue', '5000-496', '{}'::json, NOW(), NOW());",
        )
        .await
        .unwrap();

    let issue_doc = json!({
        "source": "test", "volume_id": "4050", "method": "title_year",
        "repair": "fixed", "prior_pointer": null,
        "confirmed_issue_mapping_ids": [86431, "86432"]
    });
    client
        .execute(
            "INSERT INTO public.issue_external_identity_mappings
               (id, issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
             VALUES ($1, 76431, 976497, 'confirmed', $2::text::json, NOW(), NOW()),
                    ($3, 76432, 976496, 'confirmed', 'null'::json, NOW(), NOW())",
            &[
                &ISSUE_MAPPING,
                &issue_doc.to_string(),
                &ISSUE_MAPPING_NON_OBJECT,
            ],
        )
        .await
        .unwrap();

    let global_issue_doc = json!({
        "proof": "p1", "volume_id": "4050",
        "confirmed_issue_mapping_ids": [], "repair_6517_20261217": "note"
    });
    client
        .execute(
            "INSERT INTO public.global_comicvine_issue_mappings
               (id, identity_key, external_identity_id, edition_key, publisher_key,
                volume_key, issue_number_key, status, provenance_source, evidence_json,
                created_at, updated_at)
             VALUES ($1, 'identity:comicvine:issue:5000-499', 976499,
                     'issue-edition:comicvine:5000-499', '', '5000', '1',
                     'confirmed', 'test', $2::text::jsonb, NOW(), NOW())",
            &[&GLOBAL_ISSUE, &global_issue_doc.to_string()],
        )
        .await
        .unwrap();

    let global_series_doc = json!({
        "source": "checked", "checked_at": "2026-12-20",
        "confirmed_series_mapping_ids": [96432]
    });
    client
        .execute(
            "INSERT INTO public.global_comicvine_series_mappings
               (id, identity_key, external_identity_id, edition_key, publisher_key,
                volume_key, status, provenance_source, confidence, evidence_json,
                created_at, updated_at)
             VALUES ($1, 'identity:comicvine:series:5000-498', 976498,
                     'series-edition:comicvine:5000-498', '', '5000',
                     'confirmed', 'test', 1.0, $2::text::jsonb, NOW(), NOW())",
            &[&GLOBAL_SERIES, &global_series_doc.to_string()],
        )
        .await
        .unwrap();

    let unresolved_doc = json!({
        "source": "adopter_participation", "reason": "missing",
        "scope": "adopter_participation", "definition_entry_id": 8800007
    });
    client
        .execute(
            "INSERT INTO public.global_cbl_definition_unresolved_references
               (id, definition_id, custom_cbl_list_id, \"position\",
                external_issue_identity_id, external_series_identity_id,
                series_name, issue_number, evidence_json, created_at)
             VALUES ($1, 8800001, NULL, 1, NULL, NULL, 'Series', '1',
                     $2::text::jsonb, NOW())",
            &[&UNRESOLVED, &unresolved_doc.to_string()],
        )
        .await
        .unwrap();

    let conflict_doc = json!({
        "user_id": "76430", "personal_mapping_id": "86432",
        "status": "candidate", "edition_key": "e99", "external_id": "5000-2",
        "method": "title_year", "volume_id": "4050", "repair": "note"
    });
    conflict_support::insert_conflict(client, CONFLICT, "issue", "e99", &conflict_doc).await;
}

async fn prepared_db() -> (Scratch, Client) {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client, &before_drop()).await;
    seed_before_drop(&client).await;
    (db, client)
}

async fn evidence_columns(client: &Client) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public'
               AND column_name = 'evidence_json'
               AND table_name IN (
                   'issue_external_identity_mappings',
                   'global_comicvine_issue_mappings',
                   'global_comicvine_mapping_conflicts',
                   'global_comicvine_series_mappings',
                   'global_cbl_definition_unresolved_references')",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

async fn evidence_triggers(client: &Client) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM pg_trigger
             WHERE tgrelid IN (
                 'public.issue_external_identity_mappings'::regclass,
                 'public.global_comicvine_issue_mappings'::regclass,
                 'public.global_comicvine_mapping_conflicts'::regclass,
                 'public.global_comicvine_series_mappings'::regclass,
                 'public.global_cbl_definition_unresolved_references'::regclass)
               AND tgname LIKE '%evidence'",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

async fn rebuilt_for(client: &Client, source_column: &str, id: i32) -> Value {
    let sql = format!(
        "SELECT COALESCE(public.mapping_evidence_as_json(e.id), '{{}}'::jsonb)::text
         FROM public.mapping_evidence e WHERE e.{source_column} = $1"
    );
    let text: String = client.query_one(&sql, &[&id]).await.unwrap().get(0);
    serde_json::from_str(&text).unwrap()
}

#[tokio::test]
async fn drop_removes_the_five_columns_and_keeps_every_typed_value() {
    let (db, mut client) = prepared_db().await;
    assert_eq!(evidence_columns(&client).await, 5);
    assert_eq!(evidence_triggers(&client).await, 5);

    run(&mut client, &all_migrations()).await;
    assert_eq!(
        evidence_columns(&client).await,
        0,
        "all five columns are gone"
    );
    assert_eq!(
        evidence_triggers(&client).await,
        0,
        "all five triggers are gone"
    );

    assert_eq!(
        rebuilt_for(&client, "issue_identity_mapping_id", ISSUE_MAPPING).await,
        json!({
            "source": "test", "match_method": "title_year", "volume_id": 4050,
            "repair": "fixed", "prior_pointer": null,
            "confirmed_issue_mapping_ids": [86431, 86432]
        })
    );
    assert_eq!(
        rebuilt_for(
            &client,
            "issue_identity_mapping_id",
            ISSUE_MAPPING_NON_OBJECT
        )
        .await,
        Value::Null,
        "a whole non-object document survives verbatim"
    );
    assert_eq!(
        rebuilt_for(&client, "global_issue_mapping_id", GLOBAL_ISSUE).await,
        json!({
            "proof": "p1", "volume_id": 4050, "repair_6517_20261217": "note"
        }),
        "an empty confirmation array normalizes to no rows"
    );
    assert_eq!(
        rebuilt_for(&client, "global_series_mapping_id", GLOBAL_SERIES).await,
        json!({
            "source": "checked", "checked_at": "2026-12-20",
            "confirmed_series_mapping_ids": [96432]
        })
    );
    assert_eq!(
        rebuilt_for(&client, "unresolved_reference_id", UNRESOLVED).await,
        json!({
            "source": "adopter_participation", "reason": "missing",
            "scope": "adopter_participation", "definition_entry_id": 8800007
        })
    );
    assert_eq!(
        conflict_support::rebuilt(&client, CONFLICT).await,
        json!({
            "user_id": 76430, "personal_mapping_id": 86432,
            "status": "candidate", "edition_key": "e99", "external_id": "5000-2",
            "match_method": "title_year", "volume_id": 4050, "repair": "note"
        })
    );

    // Post-drop app writers insert without the retired column and store typed
    // evidence directly, exactly as #8084 does.
    client
        .execute(
            "INSERT INTO public.global_cbl_definition_unresolved_references
               (id, definition_id, custom_cbl_list_id, \"position\",
                external_issue_identity_id, external_series_identity_id,
                series_name, issue_number, created_at)
             VALUES (8800401, 8800001, NULL, 2, NULL, NULL, 'Series', '2', NOW())",
            &[],
        )
        .await
        .unwrap();
    client
        .execute(
            "SELECT public.mapping_evidence_sync_unresolved_reference(
                 8800401, '{\"source\":\"adopter_participation\",\"reason\":\"late\"}'::jsonb)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rebuilt_for(&client, "unresolved_reference_id", 8800401).await,
        json!({"source": "adopter_participation", "reason": "late"})
    );

    db.drop_database().await;
}

#[tokio::test]
async fn drop_accepts_unresolved_reference_written_by_new_app_path_before_drop() {
    let (db, mut client) = prepared_db().await;

    // #8084 app path: insert without evidence_json (column keeps default '{}'),
    // then sync the typed copy. The legacy column and typed copy differ by
    // design for this row; the drop must accept it.
    client
        .execute(
            "INSERT INTO public.global_cbl_definition_unresolved_references
               (id, definition_id, custom_cbl_list_id, \"position\",
                external_issue_identity_id, external_series_identity_id,
                series_name, issue_number, created_at)
             VALUES (8800402, 8800001, NULL, 2, NULL, NULL, 'Series', '2', NOW())",
            &[],
        )
        .await
        .unwrap();
    client
        .execute(
            "SELECT public.mapping_evidence_sync_unresolved_reference(
                 8800402, '{\"source\":\"adopter_participation\",\"reason\":\"missing\"}'::jsonb)",
            &[],
        )
        .await
        .unwrap();

    run(&mut client, &all_migrations()).await;
    assert_eq!(evidence_columns(&client).await, 0);

    assert_eq!(
        rebuilt_for(&client, "unresolved_reference_id", 8800402).await,
        json!({"source": "adopter_participation", "reason": "missing"})
    );

    db.drop_database().await;
}

#[tokio::test]
async fn drop_refuses_missing_or_mismatched_typed_values_on_every_table() {
    let cases: [(&str, &str); 5] = [
        (
            "issue_external_identity_mappings",
            "DELETE FROM public.mapping_evidence \
             WHERE issue_identity_mapping_id = 96490",
        ),
        (
            "global_comicvine_issue_mappings",
            "UPDATE public.mapping_evidence SET proof = 'wrong' \
             WHERE global_issue_mapping_id = 96495",
        ),
        (
            "global_comicvine_series_mappings",
            "DELETE FROM public.mapping_evidence_series_confirmations \
             WHERE evidence_id = (SELECT id FROM public.mapping_evidence \
                                  WHERE global_series_mapping_id = 96498)",
        ),
        (
            "global_cbl_definition_unresolved_references",
            "DELETE FROM public.mapping_evidence WHERE unresolved_reference_id = 8800400",
        ),
        (
            "global_comicvine_mapping_conflicts",
            "UPDATE public.mapping_conflict_facts SET competing_status = 'rejected' \
             WHERE conflict_id = 96499",
        ),
    ];

    for (table, mutation) in cases {
        let (db, mut client) = prepared_db().await;
        client.batch_execute(mutation).await.unwrap();
        let error = match try_run(&mut client, &all_migrations()).await {
            Ok(()) => panic!("the drop must refuse ({table})"),
            Err(error) => error,
        };
        assert!(
            error.contains("#7658 drop refused")
                && error.contains(table)
                && error.contains("differs from the typed copy"),
            "the refusal names the table and the value mismatch: {error}"
        );
        assert_eq!(
            evidence_columns(&client).await,
            5,
            "a refused drop keeps every column ({table})"
        );
        assert_eq!(
            evidence_triggers(&client).await,
            5,
            "a refused drop keeps every trigger ({table})"
        );
        db.drop_database().await;
    }
}
