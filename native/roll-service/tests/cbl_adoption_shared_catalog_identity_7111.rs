#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #7111: shared source-backed definitions are keyed by the
//! catalog source and its authored entry sequence, not by one reader's mode,
//! subset, exclusions, holds or progress. Reader adaptations stay personal;
//! existing adoption links are never re-pointed by a later catalog revision.

#[path = "fixtures/cbl/shared_catalog_identity_7111.rs"]
mod support;

use axum::http::StatusCode;
use comicpile_roll_service::db;
use serde_json::json;
use support::*;

#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str = "test_support::test_state test_support::reset_for_test";

#[tokio::test]
async fn readers_with_different_adaptations_share_one_catalog_definition_7111() {
    let (state, _db) = database().await;
    let (token_a, csrf_a) = register_and_login(&state, "cp-7111-shared-a").await;
    let (token_b, csrf_b) = register_and_login(&state, "cp-7111-shared-b").await;
    let user_a = user_id_for(&state, "cp-7111-shared-a").await;
    let conn = db::checkout(&state).await.expect("seed db");
    // A prefers loose lists; B keeps the strict default. Preferences never
    // enter the shared identity.
    conn.execute(
        "INSERT INTO user_preferences (user_id, default_reading_list_mode, created_at, updated_at) \
         VALUES ($1, 'loose', NOW(), NOW())",
        &[&user_a],
    )
    .await
    .expect("A prefers loose lists");
    seed_source(
        &conn,
        711101,
        "h-7111a",
        "rev-7111a",
        "DC/Test/7111-shared.cbl",
        &[
            (0, "Alpha", "1", Some(711111), Some(711121)),
            (1, "Beta", "2", Some(711112), Some(711122)),
            (2, "Mystery", "5", None, Some(711123)),
        ],
    )
    .await;
    drop(conn);

    let url = "/api/v2/reading-lists/711101/adoption-commits";
    // A adopts a customized subset (one exclusion) in loose mode.
    let (status, first) = authed_json(
        &state,
        "POST",
        url,
        &token_a,
        &csrf_a,
        Some(adoption_body("h-7111a", "rev-7111a", "a-7111", &[1])),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {first}");
    let list_a = first["custom_cbl_list_id"].as_i64().expect("list A") as i32;
    let version_a = first["list_version"].as_i64().expect("A version") as i32;
    // B adopts the full selection in strict mode.
    let (status, second) = authed_json(
        &state,
        "POST",
        url,
        &token_b,
        &csrf_b,
        Some(adoption_body("h-7111a", "rev-7111a", "b-7111", &[])),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {second}");
    let list_b = second["custom_cbl_list_id"].as_i64().expect("list B") as i32;

    let conn = db::checkout(&state).await.expect("verify shared identity");
    let definition_a = definition_id_for_list(&conn, list_a)
        .await
        .expect("A linked");
    assert_eq!(
        definition_id_for_list(&conn, list_b).await,
        Some(definition_a),
        "different modes, subsets and exclusions share one catalog definition"
    );
    assert_eq!(definitions_for_source(&conn, 711101).await, 1);
    let header = conn
        .query_one(
            "SELECT mode, definition_key FROM global_cbl_definitions WHERE id = $1",
            &[&definition_a],
        )
        .await
        .expect("definition header");
    assert_eq!(
        header.get::<_, String>(0),
        "strict",
        "the catalog template default is deterministic"
    );
    let key: String = header.get(1);
    assert!(key.starts_with("source_list:711101:"), "key={key}");
    let entry_counts = conn
        .query_one(
            "SELECT count(*)::bigint, count(issue_id)::bigint \
             FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&definition_a],
        )
        .await
        .expect("definition entries");
    assert_eq!(
        entry_counts.get::<_, i64>(0),
        2,
        "entries mirror the catalog's identified comics only"
    );
    assert_eq!(entry_counts.get::<_, i64>(1), 0, "no reader-local issue id");
    let unresolved = conn
        .query_one(
            "SELECT count(*)::bigint, min(ur.series_name), min(ur.issue_number), \
                    count(ur.custom_cbl_list_id)::bigint \
             FROM global_cbl_definition_unresolved_references ur \
             JOIN mapping_evidence me ON me.unresolved_reference_id = ur.id \
             WHERE ur.definition_id = $1 \
               AND public.mapping_evidence_as_json(me.id)->>'reason' \
                   = 'missing_external_issue_identity'",
            &[&definition_a],
        )
        .await
        .expect("shared unresolved evidence");
    assert_eq!(unresolved.get::<_, i64>(0), 1);
    assert_eq!(
        unresolved.get::<_, Option<String>>(1).as_deref(),
        Some("Mystery")
    );
    assert_eq!(unresolved.get::<_, Option<String>>(2).as_deref(), Some("5"));
    assert_eq!(
        unresolved.get::<_, i64>(3),
        0,
        "catalog evidence is shared, not attributed to one reader's list"
    );
    let mode_a: String = conn
        .query_one(
            "SELECT mode FROM custom_cbl_lists WHERE id = $1",
            &[&list_a],
        )
        .await
        .expect("A mode")
        .get(0);
    let mode_b: String = conn
        .query_one(
            "SELECT mode FROM custom_cbl_lists WHERE id = $1",
            &[&list_b],
        )
        .await
        .expect("B mode")
        .get(0);
    assert_eq!((mode_a.as_str(), mode_b.as_str()), ("loose", "strict"));
    assert_eq!(
        entries_for_list(&conn, list_a).await,
        1,
        "A's exclusion stays personal: one identified entry remains, Mystery is unresolved"
    );
    drop(conn);

    // An explicit version-guarded update rewrites A's personal selection.
    let mut update = adoption_body("h-7111a", "rev-7111a", "a-update-7111", &[0, 1]);
    update["list_version"] = json!(version_a);
    let (status, updated) = authed_json(&state, "POST", url, &token_a, &csrf_a, Some(update)).await;
    assert_eq!(status, StatusCode::OK, "{status} {updated}");
    assert_eq!(updated["custom_cbl_list_id"], list_a, "{updated}");

    let conn = db::checkout(&state)
        .await
        .expect("verify adaptation stability");
    assert_eq!(
        definition_id_for_list(&conn, list_a).await,
        Some(definition_a),
        "an explicit update stays linked to the definition it first adopted"
    );
    // A changes personal mode and gates an entry as a hold. Shared identity
    // and every other reader are untouched.
    conn.execute(
        "UPDATE custom_cbl_lists SET mode = 'strict' WHERE id = $1",
        &[&list_a],
    )
    .await
    .expect("A mode change");
    conn.execute(
        "UPDATE custom_cbl_entries SET gate = 'hold' WHERE list_id = $1",
        &[&list_a],
    )
    .await
    .expect("A hold");
    assert_eq!(
        definition_id_for_list(&conn, list_a).await,
        Some(definition_a)
    );
    assert_eq!(
        definition_id_for_list(&conn, list_b).await,
        Some(definition_a)
    );
    let template_mode: String = conn
        .query_one(
            "SELECT mode FROM global_cbl_definitions WHERE id = $1",
            &[&definition_a],
        )
        .await
        .expect("template mode")
        .get(0);
    assert_eq!(template_mode, "strict");
    assert_eq!(
        entries_for_list(&conn, list_b).await,
        2,
        "B's personal list is unchanged by A's edits: two identified entries, Mystery is unresolved"
    );
}

#[tokio::test]
async fn catalog_revision_reuses_definition_and_sequence_change_forks_7111() {
    let (state, _db) = database().await;
    let (token_a, csrf_a) = register_and_login(&state, "cp-7111-rev-a").await;
    let (token_b, csrf_b) = register_and_login(&state, "cp-7111-rev-b").await;
    let (token_c, csrf_c) = register_and_login(&state, "cp-7111-rev-c").await;
    let conn = db::checkout(&state).await.expect("seed db");
    seed_source(
        &conn,
        711201,
        "h-7111r1",
        "rev-7111r1",
        "DC/Test/7111-revision.cbl",
        &[
            (0, "Alpha", "1", Some(711211), Some(711221)),
            (1, "Alpha", "2", Some(711212), Some(711221)),
        ],
    )
    .await;
    drop(conn);

    let url = "/api/v2/reading-lists/711201/adoption-commits";
    let (status, first) = authed_json(
        &state,
        "POST",
        url,
        &token_a,
        &csrf_a,
        Some(adoption_body("h-7111r1", "rev-7111r1", "a-r1", &[])),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {first}");
    let list_a = first["custom_cbl_list_id"].as_i64().expect("list A") as i32;
    let version_a = first["list_version"].as_i64().expect("A version") as i32;
    let conn = db::checkout(&state).await.expect("A definition");
    let definition_a = definition_id_for_list(&conn, list_a)
        .await
        .expect("A linked");
    drop(conn);

    // Revision-only catalog update: identical authored sequence, new hash.
    let conn = db::checkout(&state).await.expect("catalog revision");
    conn.execute(
        "UPDATE cbl_source_lists SET revision_sha = 'rev-7111r2', content_hash = 'h-7111r2' \
         WHERE id = 711201",
        &[],
    )
    .await
    .expect("revision-only catalog update");
    drop(conn);
    let (status, second) = authed_json(
        &state,
        "POST",
        url,
        &token_b,
        &csrf_b,
        Some(adoption_body("h-7111r2", "rev-7111r2", "b-r2", &[])),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {second}");
    let list_b = second["custom_cbl_list_id"].as_i64().expect("list B") as i32;
    let conn = db::checkout(&state).await.expect("revision reuse");
    assert_eq!(
        definition_id_for_list(&conn, list_b).await,
        Some(definition_a),
        "a revision-only change reuses the definition"
    );
    assert_eq!(definitions_for_source(&conn, 711201).await, 1);
    drop(conn);

    // A real catalog sequence change: one authored entry is appended. This is
    // a new definition, but it must not replace existing adoptions.
    let conn = db::checkout(&state).await.expect("catalog change");
    conn.execute(
        "INSERT INTO external_identities \
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES (711213, 'comicvine', 'issue', '4000-711213', '{}'::json, NOW(), NOW())",
        &[],
    )
    .await
    .expect("new catalog identity");
    conn.execute(
        "INSERT INTO cbl_source_entries \
           (id, list_id, \"position\", series_name, issue_number, volume_year, \
            publication_year, external_series_identity_id, \
            external_issue_identity_id, created_at) \
         VALUES (711230, 711201, 2, 'Beta', '3', 2024, 2024, NULL, 711213, NOW())",
        &[],
    )
    .await
    .expect("appended catalog entry");
    conn.execute(
        "UPDATE cbl_source_lists SET revision_sha = 'rev-7111r3', \
         content_hash = 'h-7111r3', declared_issue_count = 3 WHERE id = 711201",
        &[],
    )
    .await
    .expect("sequence change revision");
    drop(conn);
    let (status, third) = authed_json(
        &state,
        "POST",
        url,
        &token_c,
        &csrf_c,
        Some(adoption_body("h-7111r3", "rev-7111r3", "c-r3", &[])),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{status} {third}");
    let list_c = third["custom_cbl_list_id"].as_i64().expect("list C") as i32;
    let conn = db::checkout(&state).await.expect("sequence fork");
    let definition_c = definition_id_for_list(&conn, list_c)
        .await
        .expect("C linked");
    assert_ne!(
        definition_c, definition_a,
        "a changed catalog sequence is a new definition"
    );
    assert_eq!(
        definition_id_for_list(&conn, list_a).await,
        Some(definition_a),
        "A's adoption is not replaced"
    );
    assert_eq!(
        definition_id_for_list(&conn, list_b).await,
        Some(definition_a),
        "B's adoption is not replaced"
    );
    assert_eq!(definitions_for_source(&conn, 711201).await, 2);
    assert_eq!(
        entries_for_definition(&conn, definition_a).await,
        2,
        "the old definition is never rewritten"
    );
    drop(conn);

    // A explicit version-guarded update against the new catalog revision still
    // stays linked to the definition A originally adopted.
    let mut update = adoption_body("h-7111r3", "rev-7111r3", "a-update-r3", &[]);
    update["list_version"] = json!(version_a);
    let (status, updated) = authed_json(&state, "POST", url, &token_a, &csrf_a, Some(update)).await;
    assert_eq!(status, StatusCode::OK, "{status} {updated}");
    assert_eq!(updated["custom_cbl_list_id"], list_a, "{updated}");
    let conn = db::checkout(&state).await.expect("explicit update link");
    assert_eq!(
        definition_id_for_list(&conn, list_a).await,
        Some(definition_a),
        "an explicit update never re-points the original definition"
    );
    assert_eq!(
        entries_for_list(&conn, list_a).await,
        3,
        "the personal list takes the new catalog revision"
    );
}
