#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7644 DB-backed checks for
//! `U1797960483__mapping_evidence_series_and_unresolved`: the backfill copies
//! `global_comicvine_series_mappings.evidence_json` and
//! `global_cbl_definition_unresolved_references.evidence_json` into
//! `mapping_evidence` (with `mapping_evidence_series_confirmations`), the read
//! path rebuilds what the JSON held, the triggers keep the typed rows in step
//! with later writes, and the strict backfill stops on a value that does not
//! fit.

#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/migration_files.rs"]
mod migration_files;
#[path = "support/mapping_evidence_series.rs"]
mod series;

use comicvine::Scratch;
use serde_json::json;
use series::{
    insert_series, insert_unresolved, migrate_all, migrate_before, rebuilt_series,
    rebuilt_unresolved, series_counts, series_fixtures, unresolved_counts, unresolved_fixtures,
    SEED, TARGET_SERIES_MAPPINGS,
};

#[tokio::test]
async fn backfill_copies_series_and_unresolved_evidence_and_the_read_path_rebuilds_it() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    let series_rows = series_fixtures();
    for (index, (stored, _)) in series_rows.iter().enumerate() {
        insert_series(&client, index as i32 + 1, stored).await;
    }
    let unresolved_rows = unresolved_fixtures();
    for (index, (stored, _)) in unresolved_rows.iter().enumerate() {
        insert_unresolved(&client, index as i32 + 1, stored).await;
    }

    migrate_all(&mut client).await.unwrap();

    let (copied, confirmations, repairs) = series_counts(&client).await;
    assert_eq!(
        copied,
        TARGET_SERIES_MAPPINGS + series_rows.len() as i64,
        "one evidence row per series mapping"
    );
    assert_eq!(
        confirmations, 4,
        "3 ordered ids (one duplicate) + 1 string id"
    );
    assert_eq!(repairs, 0, "every measured series shape fits");
    for (index, (stored, expected)) in series_rows.iter().enumerate() {
        assert_eq!(
            rebuilt_series(&client, 8800200 + index as i32 + 1).await,
            *expected,
            "series fixture {index} stored as {stored}"
        );
    }

    let (unresolved_copied, unresolved_repairs) = unresolved_counts(&client).await;
    assert_eq!(
        unresolved_copied,
        unresolved_rows.len() as i64,
        "one evidence row per unresolved reference"
    );
    assert_eq!(unresolved_repairs, 0, "every unresolved shape fits");
    for (index, (stored, expected)) in unresolved_rows.iter().enumerate() {
        assert_eq!(
            rebuilt_unresolved(&client, 8800300 + index as i32 + 1).await,
            *expected,
            "unresolved fixture {index} stored as {stored}"
        );
    }

    let order: Vec<i32> = client
        .query(
            "SELECT c.global_series_mapping_id FROM mapping_evidence_series_confirmations c
             JOIN mapping_evidence e ON e.id = c.evidence_id
             WHERE e.global_series_mapping_id = 8800205 ORDER BY c.ordinal",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        order,
        [8800103, 8800101, 8800103],
        "array order and duplicates kept"
    );
    let scope: String = client
        .query_one(
            "SELECT scope FROM mapping_evidence WHERE unresolved_reference_id = 8800302",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(scope, "adopter_participation");

    // A second copy pass keeps one evidence row and no extra derived rows.
    client
        .query(
            "SELECT public.mapping_evidence_sync_global_series_mapping(m.id, m.evidence_json)
             FROM public.global_comicvine_series_mappings m
             WHERE m.id > 8800100 AND m.id < 8800200",
            &[],
        )
        .await
        .unwrap();
    client
        .query(
            "SELECT public.mapping_evidence_sync_unresolved_reference(r.id, r.evidence_json)
             FROM public.global_cbl_definition_unresolved_references r",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        series_counts(&client).await,
        (TARGET_SERIES_MAPPINGS + series_rows.len() as i64, 4, 0)
    );
    assert_eq!(
        unresolved_counts(&client).await,
        (unresolved_rows.len() as i64, 0)
    );
    db.drop_database().await;
}

#[tokio::test]
async fn a_document_that_is_not_an_object_reads_back_verbatim() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    // JSON null, a scalar and an array. The writer keeps the whole document in
    // one `unparsed` repair with field '', and the read path must return it
    // instead of {}.
    let documents = [json!(null), json!("scalar"), json!([1, "two", {"x": null}])];
    for (index, document) in documents.iter().enumerate() {
        insert_series(&client, index as i32 + 1, document).await;
    }

    migrate_all(&mut client).await.unwrap();

    for (index, document) in documents.iter().enumerate() {
        assert_eq!(
            rebuilt_series(&client, 8800200 + index as i32 + 1).await,
            *document,
            "document {index} stored as {document}"
        );
    }
    db.drop_database().await;
}

#[tokio::test]
async fn the_triggers_keep_typed_rows_in_step_and_never_block_a_write() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    migrate_all(&mut client).await.unwrap();

    insert_series(
        &client,
        1,
        &json!({"source": "first", "confirmed_series_mapping_ids": [8800101]}),
    )
    .await;
    assert_eq!(
        rebuilt_series(&client, 8800201).await,
        json!({"source": "first", "confirmed_series_mapping_ids": [8800101]})
    );

    client
        .execute(
            "UPDATE global_comicvine_series_mappings
             SET evidence_json = '{\"volume_id\": \"2\",
                                   \"confirmed_series_mapping_ids\": [8800102, 8800103],
                                   \"repair_6517_20261217\": {\"after\": \"x\"}}'::jsonb
             WHERE id = 8800201",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rebuilt_series(&client, 8800201).await,
        json!({"volume_id": 2, "confirmed_series_mapping_ids": [8800102, 8800103],
               "repair_6517_20261217": {"after": "x"}}),
        "an update replaces the typed row and its derived rows"
    );

    // A status-only update does not touch the evidence copy.
    client
        .execute(
            "UPDATE global_comicvine_series_mappings SET status = 'candidate' WHERE id = 8800201",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rebuilt_series(&client, 8800201).await["volume_id"],
        json!(2)
    );

    // At run time a value that does not fit is kept, and the write succeeds.
    insert_series(
        &client,
        2,
        &json!({"volume_id": "not-a-number", "brand_new_key": {"x": 1},
                "confirmed_series_mapping_ids": [8800101, "not-an-int"]}),
    )
    .await;
    assert_eq!(
        rebuilt_series(&client, 8800202).await,
        json!({"volume_id": "not-a-number", "brand_new_key": {"x": 1},
               "confirmed_series_mapping_ids": [8800101, "not-an-int"]})
    );
    let unparsed: Vec<String> = client
        .query(
            "SELECT r.field FROM mapping_evidence_repairs r
             JOIN mapping_evidence e ON e.id = r.evidence_id
             WHERE e.global_series_mapping_id = 8800202 AND r.repair_tag = 'unparsed'
             ORDER BY r.field",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        unparsed,
        ["brand_new_key", "confirmed_series_mapping_ids", "volume_id"]
    );

    // A dangling series confirmation id is a repair, not an unparsed value.
    insert_series(
        &client,
        3,
        &json!({"confirmed_series_mapping_ids": [8800101, 999999]}),
    )
    .await;
    assert_eq!(
        rebuilt_series(&client, 8800203).await,
        json!({"confirmed_series_mapping_ids": [8800101, 999999]})
    );
    let dangling: Vec<String> = client
        .query(
            "SELECT r.field FROM mapping_evidence_repairs r
             JOIN mapping_evidence e ON e.id = r.evidence_id
             WHERE e.global_series_mapping_id = 8800203 AND r.repair_tag = 'dangling'",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(dangling, ["confirmed_series_mapping_ids"]);

    // The unresolved reference trigger copies and updates the typed row.
    insert_unresolved(
        &client,
        1,
        &json!({"scope": "adopter_participation", "reason": "adopter_issue_not_found",
                "definition_entry_id": 8800007, "definition_issue_id": 8800011,
                "external_issue_identity_id": 977441}),
    )
    .await;
    assert_eq!(
        rebuilt_unresolved(&client, 8800301).await,
        json!({"scope": "adopter_participation", "reason": "adopter_issue_not_found",
               "definition_entry_id": 8800007, "definition_issue_id": 8800011,
               "external_issue_identity_id": 977441})
    );
    client
        .execute(
            "UPDATE global_cbl_definition_unresolved_references
             SET evidence_json = '{\"scope\": \"adopter_participation\",
                                   \"reason\": \"duplicate_resolved_issue\",
                                   \"definition_entry_id\": 999999}'::jsonb
             WHERE id = 8800301",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        rebuilt_unresolved(&client, 8800301).await,
        json!({"scope": "adopter_participation", "reason": "duplicate_resolved_issue",
               "definition_entry_id": 999999}),
        "a dangling typed reference stays in repairs"
    );

    // An unknown scope is kept in repairs and never fails the write.
    insert_unresolved(
        &client,
        2,
        &json!({"scope": "future_scope", "brand_new_key": "x"}),
    )
    .await;
    assert_eq!(
        rebuilt_unresolved(&client, 8800302).await,
        json!({"scope": "future_scope", "brand_new_key": "x"})
    );
    let unparsed_unresolved: Vec<String> = client
        .query(
            "SELECT r.field FROM mapping_evidence_repairs r
             JOIN mapping_evidence e ON e.id = r.evidence_id
             WHERE e.unresolved_reference_id = 8800302 AND r.repair_tag = 'unparsed'
             ORDER BY r.field",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(unparsed_unresolved, ["brand_new_key", "scope"]);

    // The evidence and its derived rows go away with their source row.
    client
        .execute(
            "DELETE FROM global_comicvine_series_mappings WHERE id IN (8800201, 8800202, 8800203)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        series_counts(&client).await,
        (TARGET_SERIES_MAPPINGS, 0, 0),
        "series evidence cascades with its mapping; seeded targets remain"
    );
    client
        .execute(
            "DELETE FROM global_cbl_definition_unresolved_references WHERE id IN (8800301, 8800302)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        unresolved_counts(&client).await,
        (0, 0),
        "unresolved evidence cascades with its reference"
    );
    db.drop_database().await;
}

#[tokio::test]
async fn the_backfill_stops_with_a_report_when_a_value_does_not_fit() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_before(&mut client).await;
    client.batch_execute(SEED).await.unwrap();
    insert_series(&client, 1, &json!({"proof": {"nested": true}})).await;
    insert_series(
        &client,
        2,
        &json!({"confirmed_series_mapping_ids": "not-an-array"}),
    )
    .await;
    insert_series(
        &client,
        3,
        &json!({"confirmed_series_mapping_ids": [8800101, "not-an-int"]}),
    )
    .await;
    insert_unresolved(&client, 1, &json!({"scope": "other_scope"})).await;
    insert_unresolved(&client, 2, &json!({"unknown_key": 1})).await;

    let error = migrate_all(&mut client)
        .await
        .expect_err("the strict backfill must stop");
    let message = format!("{error:?}");
    assert!(
        message.contains("proof=1")
            && message.contains("confirmed_series_mapping_ids=2")
            && message.contains("scope=1")
            && message.contains("unknown_key=1"),
        "the report names each key: {message}"
    );
    let confirmations: Option<String> = client
        .query_one(
            "SELECT to_regclass('public.mapping_evidence_series_confirmations')::text",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        confirmations, None,
        "nothing from the failed migration stays"
    );
    let copied: i64 = client
        .query_one(
            "SELECT (SELECT count(*) FROM mapping_evidence WHERE global_series_mapping_id IS NOT NULL)
                  + (SELECT count(*) FROM mapping_evidence WHERE unresolved_reference_id IS NOT NULL)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(copied, 0, "nothing was copied before the RAISE");
    db.drop_database().await;
}
