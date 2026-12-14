#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6288: global CBL definition discovery and trusted authored edits.
//!
//! DB-backed HTTP tests over the canonical migration schema: two synthetic
//! readers discover the same source-backed and custom definitions, adoption
//! state is per-reader, unauthorized edits fail 403, stale revisions fail
//! 409, and a successful authority edit propagates authored fields into
//! every participation while preserving personal skipped/overlap state.

#[allow(dead_code)]
mod global_cbl_common;

use axum::{body::Body, http::Request, http::StatusCode};
use comicpile_roll_service::{config::Config, test_support, AppState};
use global_cbl_common::*;
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

use serde_json::{json, Value};

#[tokio::test]
async fn discovery_lists_and_reads_definitions_with_revision_and_adoption_state() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-authority").await;
    let reader_b = register(&state, "global-reader-b").await;
    let _reader_c = register(&state, "global-reader-c").await;
    seed_world(&state, authority.id, reader_b.id, _reader_c.id).await;

    // Unauthenticated discovery is rejected.
    let (status, ..) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri("/api/v2/globalCblDefinitions")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Bounded paging over both definitions advances with an opaque token.
    let (status, first) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?page_size=1",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["definitions"].as_array().unwrap().len(), 1);
    let token = first["next_page_token"].as_str().unwrap().to_owned();
    let (status, second) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions?page_size=1&page_token={token}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["definitions"].as_array().unwrap().len(), 1);
    assert_ne!(
        first["definitions"][0]["id"], second["definitions"][0]["id"],
        "continuation must advance the page"
    );

    // Detail carries authored order, revision state, shared unresolved
    // evidence, and the authored/personal field classification.
    let (status, detail) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["name"], "Shared Source Event");
    assert_eq!(detail["mode"], "loose");
    assert_eq!(detail["source_cbl_source_list_id"], 9201);
    assert_eq!(detail["source_revision_sha"], "rev-global");
    assert_eq!(detail["is_authority"], false);
    assert_eq!(detail["my_adoption_id"], Value::Null);
    assert!(
        !detail["revision"].as_str().unwrap().is_empty(),
        "revision state must be inspectable: {detail}"
    );
    let entries = detail["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0]["position"], 0);
    assert_eq!(entries[0]["external_issue_identity_id"], 8101);
    assert_eq!(entries[1]["is_checkpoint"], true);
    assert_eq!(entries[1]["checkpoint_target_issue_ids"], json!([7101]));
    assert_eq!(entries[1]["gate"], "after_previous");
    assert_eq!(detail["unresolved_references"].as_array().unwrap().len(), 1);
    assert_eq!(detail["unresolved_references"][0]["issue_number"], "4");
    assert_eq!(
        detail["my_unresolved_references"].as_array().unwrap().len(),
        0
    );
    assert!(detail["authored_fields"]
        .as_array()
        .unwrap()
        .iter()
        .any(|field| field == "mode"));
    assert!(detail["personal_fields"]
        .as_array()
        .unwrap()
        .iter()
        .any(|field| field == "entries.skipped"));

    // The authority sees itself flagged; a missing definition is a 404.
    let (status, authority_detail) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{authority_detail}");
    assert_eq!(authority_detail["is_authority"], true);
    assert!(authority_detail["my_adoption_id"].as_i64().is_some());
    let (status, _) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions/999999",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn unauthorized_and_stale_edits_fail_without_mutating_the_definition() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-editor").await;
    let reader_b = register(&state, "global-outsider").await;
    let reader_c = register(&state, "global-bystander").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    let (status, detail) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let revision = detail["revision"].as_str().unwrap().to_owned();

    // A non-authority edit is forbidden, even with a current revision.
    let (status, body) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &reader_b,
        Some(json!({ "expected_revision": revision, "name": "Hijacked" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // A stale revision from the authority conflicts and changes nothing.
    let (status, body) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        Some(json!({ "expected_revision": "stale-revision-value", "name": "Hijacked" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body.to_string()
            .contains("global_cbl_definition_revision_conflict"),
        "conflict must name the fencing code: {body}"
    );

    // Invalid authored entries are rejected against the current revision.
    let (status, body) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        Some(json!({
            "expected_revision": revision,
            "entries": [{ "external_issue_identity_id": 8102, "gate": "bogus" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // None of the failed edits mutated the definition.
    let (status, after) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["name"], "Shared Source Event");
    assert_eq!(after["revision"].as_str().unwrap(), revision);
}

#[tokio::test]
async fn successful_edit_propagates_authored_fields_and_preserves_personal_state() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-prop-authority").await;
    let reader_b = register(&state, "global-prop-reader").await;
    let reader_c = register(&state, "global-prop-other").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    // Reader B adopts, then records personal state on their participation.
    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE custom_cbl_entries SET skipped = true WHERE list_id = $1 AND issue_id = 7202",
        &[&b_list_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_overlap_decisions \
           (user_id, list_id, continuing_external_identity_id, waiting_external_identity_id, created_at, updated_at) \
         VALUES ($1, $2, 8100, 8109, NOW(), NOW())",
        &[&reader_b.id, &b_list_id],
    )
    .await
    .unwrap();

    let (status, detail) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let old_revision = detail["revision"].as_str().unwrap().to_owned();

    // Trusted edit: rename and reorder (loose mode, no order gates, so the
    // new sequence stays cycle-safe against each reader's series order).
    let (status, edited) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        Some(json!({
            "expected_revision": old_revision,
            "name": "Shared Source Event II",
            "entries": [
                { "external_issue_identity_id": 8103, "issue_id": 7103,
                  "is_checkpoint": true, "checkpoint_target_issue_ids": [7101], "gate": "none" },
                { "external_issue_identity_id": 8101, "issue_id": 7101, "gate": "none" },
                { "external_issue_identity_id": 8102, "issue_id": 7102, "gate": "none" }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(
        edited["propagated_adoption_count"], 2,
        "authority + reader B"
    );
    assert_eq!(edited["definition"]["name"], "Shared Source Event II");
    assert_ne!(
        edited["definition"]["revision"].as_str().unwrap(),
        old_revision,
        "a successful edit must advance the revision"
    );

    // B's participation reflects the authored rename/reorder/checkpoint,
    // mapped to B's own issues, with B's skipped flag preserved.
    let (status, b_list) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{b_list_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b_list}");
    assert_eq!(b_list["name"], "Shared Source Event II");
    assert_eq!(entry_issue_ids(&b_list), vec![7203, 7201, 7202]);
    let entries = b_list["entries"].as_array().unwrap();
    assert_eq!(entries[0]["is_checkpoint"], true);
    assert_eq!(entries[0]["checkpoint_target_issue_ids"], json!([7201]));
    assert_eq!(entries[2]["skipped"], true, "personal skip preserved");

    // The authority's own participation propagated too, keeping its skip.
    let (status, a_list) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/9501",
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a_list}");
    assert_eq!(entry_issue_ids(&a_list), vec![7103, 7101, 7102]);
    assert_eq!(
        a_list["entries"][2]["skipped"], true,
        "authority personal skip preserved"
    );

    // Personal state outside the projection is untouched by adoption+edit.
    let b_decisions: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_overlap_decisions WHERE list_id = $1",
            &[&b_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(b_decisions, 1, "B overlap decision preserved");
    let a_decisions: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_overlap_decisions WHERE list_id = 9501",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(a_decisions, 1, "authority overlap decision preserved");
    let b_issue_row = conn
        .query_one(
            "SELECT status, read_at IS NOT NULL FROM issues WHERE id = 7201",
            &[],
        )
        .await
        .unwrap();
    let b_issue: (String, bool) = (b_issue_row.get(0), b_issue_row.get(1));
    assert_eq!(
        b_issue,
        ("read".to_string(), true),
        "adoption/edit never rewrites read state"
    );
    let b_rating: f64 = conn
        .query_one("SELECT last_rating FROM threads WHERE id = 6102", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(b_rating, 4.5, "ratings untouched");
    let b_queue: i32 = conn
        .query_one("SELECT queue_position FROM threads WHERE id = 6102", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(b_queue, 22, "queue untouched");

    // Replaying the pre-edit revision now conflicts.
    let (status, body) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        Some(json!({ "expected_revision": old_revision, "name": "Too Late" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
}

/// #6943: resolve a participation's shared definition by exact list ID,
/// without scanning catalog pages. The linked definition sorts beyond the
/// first 150 catalog rows (160 `A filler` definitions precede it by name),
/// another reader's participation is a 404, and an owned unlinked legacy
/// list answers an explicit null instead of a fabricated identity.
#[tokio::test]
async fn shared_definition_lookup_by_participation_id_beyond_catalog_pages() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-lookup-authority").await;
    let reader_b = register(&state, "global-lookup-reader").await;
    let reader_c = register(&state, "global-lookup-other").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    // Push 160 definitions ahead of "Shared Source Event" in catalog order
    // (lower(name), id): beyond the old three-page/150-row scan window.
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO global_cbl_definitions \
            (definition_key, name, description, mode, authority_user_id, created_at, updated_at) \
         SELECT 'filler-' || g, 'A filler ' || lpad(g::text, 3, '0'), NULL, 'loose', $1, NOW(), NOW() \
         FROM generate_series(1, 160) g",
        &[&authority.id],
    )
    .await
    .unwrap();

    // Reader B adopts: their participation list id must resolve exactly.
    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let b_list_id = adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let b_adoption_id = adopted["adoption_id"].as_i64().unwrap() as i32;

    // The authority's seeded participation resolves past the 150-row window.
    let (status, body) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/9501/shared-definition",
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"]["id"], SOURCE_DEF);
    assert_eq!(body["definition"]["my_custom_cbl_list_id"], 9501);
    assert!(body["definition"]["my_adoption_id"].as_i64().is_some());

    // B resolves their own participation to the same definition.
    let (status, body) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{b_list_id}/shared-definition"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"]["id"], SOURCE_DEF);
    assert_eq!(body["definition"]["my_adoption_id"], b_adoption_id);
    assert_eq!(body["definition"]["my_custom_cbl_list_id"], b_list_id);

    // Another reader's participation is indistinguishable from missing: 404.
    for (reader, list_id) in [(&reader_c, b_list_id), (&reader_b, 9501)] {
        let (status, body) = authed(
            &state,
            "GET",
            &format!("/api/v2/reading-lists/{list_id}/shared-definition"),
            reader,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body} list {list_id}");
    }
    let (status, _) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/999999/shared-definition",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Unauthenticated lookup is rejected.
    let (status, ..) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri("/api/v2/reading-lists/9501/shared-definition")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // An owned legacy list with no adoption row: explicit absence, no
    // fabricated definition identity.
    conn.execute(
        "INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at) \
         VALUES (9801, $1, 'Legacy unlinked', NULL, 'loose', NOW(), NOW())",
        &[&reader_b.id],
    )
    .await
    .unwrap();
    let (status, body) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/9801/shared-definition",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition"], Value::Null, "{body}");

    // Normal owned list loads stay bounded and intact alongside the lookup.
    let (status, body) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{b_list_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], "Shared Source Event");
    assert_eq!(entry_issue_ids(&body), vec![7201, 7202, 7203]);
}
