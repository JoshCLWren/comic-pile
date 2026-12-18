#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6288: global CBL definition discovery and trusted authored edits.
//!
//! DB-backed HTTP tests over the canonical migration schema: two synthetic
//! readers discover the same source-backed and custom definitions, adoption
//! state is per-reader, unauthorized edits fail 403, stale revisions fail
//! 409, and a successful template edit leaves existing personal lists,
//! including order, modes, skipped entries, and overlap decisions, intact.

#[path = "global_cbl/cutover.rs"]
mod cutover;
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
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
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
async fn template_edits_do_not_rewrite_existing_participation() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-prop-authority").await;
    let reader_b = register(&state, "global-prop-reader").await;
    let reader_c = register(&state, "global-prop-other").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    // Separate the final comic from B's natural series order, so the
    // shared loose mode and B's personal strict mode produce different frontiers.
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO threads
           (id, user_id, title, format, issues_remaining, queue_position, status, total_issues, created_at)
         VALUES (6104, $1, 'Separate frontier series', 'Comic', 1, 44, 'active', 1, NOW())",
        &[&reader_b.id],
    )
    .await
    .unwrap();
    conn.batch_execute(
        "UPDATE issues SET thread_id = 6104, position = 1 WHERE id = 7203;
         UPDATE threads SET issues_remaining = 1, total_issues = 2 WHERE id = 6102;",
    )
    .await
    .unwrap();
    drop(conn);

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
        "UPDATE custom_cbl_entries SET skipped = true WHERE list_id = $1 AND issue_id = 7201",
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

    let b_path = format!("/api/v2/reading-lists/{b_list_id}");
    let (status, b_loose) = authed(&state, "GET", &b_path, &reader_b, None).await;
    assert_eq!(status, StatusCode::OK, "{b_loose}");
    assert_eq!(b_loose["mode"], "loose");
    let (status, before_roll) = authed(
        &state,
        "GET",
        "/api/v2/roll/eligible-issue-ids",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{before_roll}");
    assert!(before_roll["issue_ids"]
        .as_array()
        .unwrap()
        .contains(&json!(7203)));

    let mut write = json!({
        "name": b_loose["name"],
        "description": b_loose["description"],
        "mode": "strict",
        "issue_ids": [7201, 7202, 7203],
        "expected_updated_at": b_loose["updated_at"]
    });
    let (mut status, mut saved) =
        authed(&state, "PUT", &b_path, &reader_b, Some(write.clone())).await;
    if status == StatusCode::CONFLICT {
        assert_eq!(
            saved["detail"]["code"], "reading_list_predecessor_confirmation_required",
            "{saved}"
        );
        write["confirmed_predecessor_changes"] = saved["detail"]["predecessor_changes"].clone();
        (status, saved) = authed(&state, "PUT", &b_path, &reader_b, Some(write)).await;
    }
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["mode"], "strict");
    let (status, b_before) = authed(&state, "GET", &b_path, &reader_b, None).await;
    assert_eq!(status, StatusCode::OK, "{b_before}");
    let a_path = "/api/v2/reading-lists/9501";
    let (status, a_before) = authed(&state, "GET", a_path, &authority, None).await;
    assert_eq!(status, StatusCode::OK, "{a_before}");
    assert_eq!(b_before["mode"], "strict");
    assert_eq!(a_before["mode"], "loose");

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

    // Change only shared metadata, as the editor does when its entries and
    // mode are unchanged. Compare both personal rows and every entry field;
    // rebuilding an identical sequence would still replace entry identities
    // and could overwrite a reader-specific mode or gate.
    let participation_snapshot = r#"
        SELECT jsonb_build_object(
            'list', to_jsonb(l),
            'entries', (
                SELECT jsonb_agg(to_jsonb(e) ORDER BY e."position", e.id)
                FROM custom_cbl_entries e WHERE e.list_id = l.id
            )
        )::text
        FROM custom_cbl_lists l WHERE l.id IN (9501, $1) ORDER BY l.id"#;
    let before: Vec<String> = conn
        .query(participation_snapshot, &[&b_list_id])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(before.len(), 2);
    let (status, renamed) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        Some(json!({
            "expected_revision": old_revision,
            "name": "Shared Source Event: editorial title",
            "description": "Editorial notes only",
            "mode": detail["mode"],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["propagated_adoption_count"], 0);
    assert_eq!(
        renamed["definition"]["name"],
        "Shared Source Event: editorial title"
    );
    assert_eq!(renamed["definition"]["description"], "Editorial notes only");
    let metadata_revision = renamed["definition"]["revision"].as_str().unwrap();
    assert_ne!(metadata_revision, old_revision);
    let after: Vec<String> = conn
        .query(participation_snapshot, &[&b_list_id])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        after, before,
        "shared metadata cannot rewrite personal rows"
    );

    // The edited mode, order, and checkpoint now affect only future adopts.
    let (status, edited) = authed(
        &state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &authority,
        Some(json!({
            "expected_revision": metadata_revision,
            "name": "Shared Source Event II",
            "mode": "strict",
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
    assert_eq!(edited["propagated_adoption_count"], 0);
    assert_eq!(edited["definition"]["mode"], "strict");
    assert_eq!(edited["definition"]["name"], "Shared Source Event II");
    assert_ne!(
        edited["definition"]["revision"].as_str().unwrap(),
        metadata_revision,
        "a successful edit must advance the revision"
    );

    let (status, b_after) = authed(&state, "GET", &b_path, &reader_b, None).await;
    assert_eq!(status, StatusCode::OK, "{b_after}");
    let (status, a_after) = authed(&state, "GET", a_path, &authority, None).await;
    assert_eq!(status, StatusCode::OK, "{a_after}");
    for field in ["id", "mode", "entries", "updated_at", "list_version"] {
        assert_eq!(b_after[field], b_before[field], "reader B changed: {field}");
        assert_eq!(
            a_after[field], a_before[field],
            "authority changed: {field}"
        );
    }

    let (status, after_roll) = authed(
        &state,
        "GET",
        "/api/v2/roll/eligible-issue-ids",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{after_roll}");
    let eligible = after_roll["issue_ids"].as_array().unwrap();
    assert!(eligible.contains(&json!(7202)), "{after_roll}");
    assert!(!eligible.contains(&json!(7203)), "{after_roll}");
    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-boundaries",
        &reader_b,
        Some(json!({"thread_ids": [6104]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let boundary = &body["threads"]["6104"];
    assert_eq!(boundary["state"], "blocked", "{body}");
    assert!(
        boundary["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|blocker| {
                blocker["kind"] == "strict_order"
                    && blocker["waiting_on"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|issue| {
                            issue["issue_id"] == 7202
                                && issue["reading_lists"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .any(|list| {
                                        list["list_id"] == b_list_id && list["mode"] == "strict"
                                    })
                        })
            }),
        "{body}"
    );
    let (status, read_view) =
        authed(&state, "GET", &format!("{b_path}/reader"), &reader_b, None).await;
    assert_eq!(status, StatusCode::OK, "{read_view}");
    assert_eq!(read_view["mode"], "strict");
    let last = read_view["entries"].as_array().unwrap().last().unwrap();
    assert_eq!(last["issue_id"], 7203);
    assert_eq!(last["availability"], "blocked");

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
