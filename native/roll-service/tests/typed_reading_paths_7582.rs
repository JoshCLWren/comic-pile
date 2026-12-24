#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7582: the reading paths answer from the typed ComicVine tables.
//!
//! Each `*_parity` test seeds varied provider metadata (missing, empty, text and
//! numeric values) and asserts the answer the metadata reads gave before the
//! move. `typed_rows_decide_where_metadata_reads_differed` pins the intended
//! differences.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

mod reader_context_support;

use axum::http::StatusCode;
use reader_context_support::*;
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

async fn identity(conn: &Conn, entity_type: &str, external_id: &str, metadata: Value) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities
             (provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES ('comicvine', $1, $2, $3::text::json, NOW(), NOW()) RETURNING id",
        &[&entity_type, &external_id, &metadata.to_string()],
    )
    .await
    .unwrap()
    .get(0)
}

async fn confirm(conn: &Conn, issue_id: i32, external_id: &str, metadata: Value) {
    let identity = identity(conn, "issue", external_id, metadata).await;
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
             (issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
         VALUES ($1, $2, 'confirmed', '{}'::json, NOW(), NOW())",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
}

async fn confirm_series(conn: &Conn, thread_id: i32, external_id: &str, metadata: Value) {
    let identity = identity(conn, "series", external_id, metadata).await;
    conn.execute(
        "INSERT INTO thread_external_series_mappings
             (thread_id, external_identity_id, status, created_at, updated_at)
         VALUES ($1, $2, 'confirmed', NOW(), NOW())",
        &[&thread_id, &identity],
    )
    .await
    .unwrap();
}

async fn call(
    state: &Arc<comicpile_roll_service::AppState>,
    token: &str,
    csrf: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Value {
    let (status, value) = send(state, authed(method, path, token, csrf, body)).await;
    assert_eq!(status, StatusCode::OK, "{path}: {value}");
    value
}

#[tokio::test]
async fn story_arc_groups_parity() {
    let (state, token, csrf, user_id, _guard) = setup_user("arc-7582").await;
    let conn = state.pool.get().await.unwrap();
    let (thread, ids) = series(
        &conn,
        user_id,
        "Local Title",
        1,
        "active",
        &[("L1", "read"), ("L2", "unread")],
    )
    .await;
    confirm(
        &conn,
        ids[0],
        "4000-101",
        json!({
            "story_arc_credits": [
                {"id": 20, "name": "Second Arc", "site_detail_url": "https://example.test/arc/20"},
                {"id": 10, "name": "First Arc"},
            ],
            "story_arc_number": 2,
            "issue_number": 7,
            "name": "Numbers",
            "cover_date": "2020-02-01",
            "site_detail_url": "https://example.test/issue/101",
            "volume": {"name": "Payload Volume"},
        }),
    )
    .await;
    // Missing values fall back to the reader's own series and issue number.
    confirm(
        &conn,
        ids[1],
        "4000-102",
        json!({"story_arcs": [{"id": 10, "name": "First Arc"}]}),
    )
    .await;
    // An unowned reference with empty and null values.
    identity(
        &conn,
        "issue",
        "4000-103",
        json!({
            "story_arc_credits": [{"id": 10, "name": "First Arc"}],
            "story_arc_number": "1",
            "issue_number": "3",
            "name": null,
            "cover_date": null,
            "volume": {},
        }),
    )
    .await;
    // No arcs at all, and an arc entry without an id, add nothing.
    identity(&conn, "issue", "4000-104", json!({"story_arc_credits": []})).await;
    identity(
        &conn,
        "issue",
        "4000-105",
        json!({"story_arc_credits": [{"name": "No Id"}]}),
    )
    .await;

    let body = call(&state, &token, &csrf, "GET", "/api/v2/storyArcGroups", None).await;
    let groups = body["groups"].as_array().unwrap();
    let summary: Vec<_> = groups
        .iter()
        .map(|group| {
            json!([
                group["comicvine_arc_id"],
                group["name"],
                group["comicvine_url"],
                group["total_reference_count"],
                group["owned_reference_count"],
            ])
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            json!([10, "First Arc", null, 3, 2]),
            json!([20, "Second Arc", "https://example.test/arc/20", 1, 1]),
        ]
    );
    let full = json!({
        "comicvine_issue_id": "4000-101",
        "comicvine_url": "https://example.test/issue/101",
        "issue_id": ids[0], "thread_id": thread, "thread_title": "Local Title",
        "series_name": "Payload Volume", "issue_number": "7", "story_arc_number": "2",
        "name": "Numbers", "cover_date": "2020-02-01", "status": "read",
        "order_key": "a00000000000000000002",
    });
    assert_eq!(
        groups[0]["members"],
        json!([
            {
                "comicvine_issue_id": "4000-102", "comicvine_url": null,
                "issue_id": ids[1], "thread_id": thread, "thread_title": "Local Title",
                "series_name": "Local Title", "issue_number": "L2", "story_arc_number": null,
                "name": null, "cover_date": null, "status": "unread", "order_key": null,
            },
            {
                "comicvine_issue_id": "4000-103", "comicvine_url": null,
                "issue_id": null, "thread_id": null, "thread_title": null,
                "series_name": null, "issue_number": "3", "story_arc_number": "1",
                "name": null, "cover_date": null, "status": null,
                "order_key": "a00000000000000000001",
            },
            full,
        ])
    );
    assert_eq!(groups[1]["members"], json!([full]));

    // The arc keyset continues by arc id.
    let first = call(
        &state,
        &token,
        &csrf,
        "GET",
        "/api/v2/storyArcGroups?page_size=1",
        None,
    )
    .await;
    assert_eq!(first["groups"][0]["comicvine_arc_id"], 10);
    let next = first["next_page_token"].as_str().unwrap();
    let second = call(
        &state,
        &token,
        &csrf,
        "GET",
        &format!("/api/v2/storyArcGroups?page_size=1&page_token={next}"),
        None,
    )
    .await;
    assert_eq!(second["groups"][0]["comicvine_arc_id"], 20);
    assert_eq!(second["next_page_token"], Value::Null);
}

#[tokio::test]
async fn reader_context_series_parity() {
    let (state, token, csrf, user_id, _guard) = setup_user("ctx-7582").await;
    let conn = state.pool.get().await.unwrap();
    let (_, ids) = series(
        &conn,
        user_id,
        "Saga",
        1,
        "active",
        &[
            ("1", "read"),
            ("2", "read"),
            ("3", "read"),
            ("4", "unread"),
            ("5", "unread"),
            ("6", "unread"),
            ("7", "unread"),
        ],
    )
    .await;
    let metadata = [
        json!({"volume_id": 4050}),
        json!({"volume": {"id": 4050, "name": 12}}),
        json!({"volume": {"id": 9999}}),
        json!({"volume": {"id": "4050", "name": "  Saga  "}}),
        json!({"volume_id": 4050, "volume_name": "Flat Name"}),
        json!({"volume": {"id": 4050, "name": ""}}),
        json!({}),
    ];
    for (index, value) in metadata.into_iter().enumerate() {
        confirm(&conn, ids[index], &format!("4000-{}", 200 + index), value).await;
    }
    for issue_id in &ids[..3] {
        conn.execute(
            "INSERT INTO events (type, timestamp, user_id, issue_id, rating)
             VALUES ('rate', NOW(), $1, $2, 4.0)",
            &[&user_id, issue_id],
        )
        .await
        .unwrap();
    }

    // (current issue, series id, series name, rated read siblings of that series)
    for (index, id, name, ratings) in [
        (3, json!("4050"), json!("Saga"), 2),
        (4, json!("4050"), json!("Flat Name"), 2),
        (5, json!("4050"), Value::Null, 2),
        (2, json!("9999"), Value::Null, 1),
        (1, json!("4050"), Value::Null, 2),
        (6, Value::Null, Value::Null, 0),
    ] {
        let body = call(
            &state,
            &token,
            &csrf,
            "GET",
            &format!("/api/v2/issues/{}/reader-context", ids[index]),
            None,
        )
        .await;
        let series = &body["series"];
        assert_eq!(series["canonical_series_id"], id, "issue {index}");
        assert_eq!(series["series_name"], name, "issue {index}");
        assert_eq!(series["ratings_count"], ratings, "issue {index}");
        let source = if id.is_null() {
            "unavailable"
        } else {
            "comicvine"
        };
        assert_eq!(series["identity_source"], source, "issue {index}");
    }
}

#[tokio::test]
async fn thread_creator_credits_parity() {
    let (state, token, csrf, user_id, _guard) = setup_user("credits-7582").await;
    let conn = state.pool.get().await.unwrap();
    let (thread, ids) = series(
        &conn,
        user_id,
        "Credits",
        1,
        "active",
        &[
            ("1", "unread"),
            ("2", "unread"),
            ("3", "unread"),
            ("4", "unread"),
            ("5", "unread"),
        ],
    )
    .await;
    confirm(
        &conn,
        ids[0],
        "4000-301",
        json!({"person_credits": [
            {"id": 7, "name": "Ann", "role": "penciler, writer"},
            {"id": "7", "name": "Ann", "role": "writer,"},
            {"id": "9", "name": "Bo"},
            {"id": 11, "name": "   ", "role": "writer"},
        ]}),
    )
    .await;
    confirm(
        &conn,
        ids[1],
        "4000-302",
        json!({"creator_credits": [{"id": 12, "name": "Cy", "role": ""}]}),
    )
    .await;
    confirm(&conn, ids[2], "4000-303", json!({"person_credits": []})).await;
    confirm(&conn, ids[3], "4000-304", json!({"person_credits": "none"})).await;
    confirm(&conn, ids[4], "4000-305", json!({})).await;

    let expected = json!([
        {"issue_id": ids[0], "creators": [
            {"creator_id": 7, "name": "Ann", "roles": ["penciler", "writer"]},
            {"creator_id": 9, "name": "Bo", "roles": []},
        ]},
        {"issue_id": ids[1], "creators": [{"creator_id": 12, "name": "Cy", "roles": []}]},
    ]);
    // v1 is retired at ingress, so its handler is mounted directly.
    let v1_router = axum::Router::new()
        .route(
            "/api/v1/threads/{thread_id}/issues/creators",
            axum::routing::get(comicpile_roll_service::thread_issues::list_thread_issue_creators),
        )
        .with_state(state.clone());
    let response = v1_router
        .oneshot(get(
            &format!("/api/v1/threads/{thread}/issues/creators"),
            &token,
            &csrf,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let v1: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v1["issues"], expected);
    let v2 = call(
        &state,
        &token,
        &csrf,
        "GET",
        &format!("/api/v2/threads/{thread}/creatorCredits"),
        None,
    )
    .await;
    assert_eq!(v2["issues"], expected);
    assert_eq!(v2["total_count"], 5);
    let page = call(
        &state,
        &token,
        &csrf,
        "GET",
        &format!(
            "/api/v2/threads/{thread}/creatorCredits?page_size=1&page_token={}",
            ids[0]
        ),
        None,
    )
    .await;
    assert_eq!(page["issues"], json!([expected[1]]));
    assert_eq!(page["next_page_token"], ids[1].to_string());
}

#[tokio::test]
async fn duplicate_check_start_year_parity() {
    let (state, token, csrf, user_id, _guard) = setup_user("dupes-7582").await;
    let conn = state.pool.get().await.unwrap();
    let cases = [
        (json!({"start_year": 1999}), json!(1999)),
        (json!({"start_year": " 2001 "}), json!(2001)),
        (json!({}), Value::Null),
        (
            json!({"start_year": "", "cover_date": "2011-05-01"}),
            json!(2011),
        ),
        (json!({"start_year": 999, "store_date": 1990}), Value::Null),
    ];
    let mut expected = Vec::new();
    for (index, (metadata, year)) in cases.into_iter().enumerate() {
        let (thread, _) = series(
            &conn,
            user_id,
            "Same Title",
            index as i32 + 1,
            "active",
            &[("1", "unread")],
        )
        .await;
        confirm_series(&conn, thread, &format!("{}", 400 + index), metadata).await;
        expected.push(json!([thread, 400 + index, year]));
    }

    let body = call(
        &state,
        &token,
        &csrf,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({"title": "Same Title"})),
    )
    .await;
    let found: Vec<_> = body["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            json!([
                item["thread_id"],
                item["comicvine_volume_id"],
                item["start_year"]
            ])
        })
        .collect();
    assert_eq!(found, expected);
}

#[tokio::test]
async fn reading_boundary_volume_label_parity() {
    let (state, token, csrf, user_id, _guard) = setup_user("boundary-7582").await;
    let conn = state.pool.get().await.unwrap();
    let cases: [(Vec<Value>, Value); 6] = [
        (vec![json!({"name": "  Saga  "})], json!("Saga")),
        (vec![json!({"name": 2099})], json!("2099")),
        (vec![json!({"name": ""})], Value::Null),
        (vec![json!({})], Value::Null),
        // Two named volumes are ambiguous; an unnamed one does not count.
        (
            vec![json!({"name": "A"}), json!({"name": "B"})],
            Value::Null,
        ),
        (vec![json!({"name": "Only"}), json!({})], json!("Only")),
    ];
    let mut volume = 500;
    let mut expected = Vec::new();
    for (index, (volumes, label)) in cases.into_iter().enumerate() {
        let (thread, _) = series(
            &conn,
            user_id,
            &format!("Series {index}"),
            index as i32 + 1,
            "active",
            &[("1", "unread")],
        )
        .await;
        for metadata in volumes {
            volume += 1;
            confirm_series(&conn, thread, &volume.to_string(), metadata).await;
        }
        expected.push((thread, label));
    }
    let thread_ids: Vec<i32> = expected.iter().map(|(thread, _)| *thread).collect();

    let body = call(
        &state,
        &token,
        &csrf,
        "POST",
        "/api/v2/reading-boundaries",
        Some(json!({"thread_ids": thread_ids})),
    )
    .await;
    for (thread, label) in expected {
        let next = &body["threads"][thread.to_string()]["next"];
        assert_eq!(next["issue"]["volume_label"], label, "{next}");
    }
}

#[tokio::test]
async fn typed_rows_decide_where_metadata_reads_differed() {
    let (state, token, csrf, user_id, _guard) = setup_user("diff-7582").await;
    let conn = state.pool.get().await.unwrap();
    let (thread, ids) = series(
        &conn,
        user_id,
        "Differences",
        1,
        "active",
        &[
            ("1", "unread"),
            ("2", "unread"),
            ("3", "read"),
            ("4", "unread"),
        ],
    )
    .await;
    // A text volume id names the same series as a numeric one.
    confirm(&conn, ids[2], "4000-603", json!({"volume_id": "4050"})).await;
    confirm(&conn, ids[3], "4000-604", json!({"volume_id": 4050})).await;
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, issue_id, rating)
         VALUES ('rate', NOW(), $1, $2, 4.0)",
        &[&user_id, &ids[2]],
    )
    .await
    .unwrap();
    // Both credit keys count, roles are lower case and sorted, and both arc keys count.
    confirm(
        &conn,
        ids[0],
        "4000-601",
        json!({
            "person_credits": [{"id": 1, "name": "Zed", "role": "Writer, Cover"}],
            "creator_credits": [{"id": 2, "name": "Amy", "role": "inker"}],
            "story_arc_credits": [],
            "story_arcs": [{"id": "30", "name": "Text Id Arc"}],
        }),
    )
    .await;
    // An identity the import cannot map has no typed row, whatever its JSON says.
    confirm(
        &conn,
        ids[1],
        "not-a-number",
        json!({
            "person_credits": [{"id": 3, "name": "Ignored", "role": "writer"}],
            "story_arc_credits": [{"id": 31, "name": "Ignored Arc"}],
            "volume": {"id": 4050, "name": "Ignored"},
        }),
    )
    .await;

    let credits = call(
        &state,
        &token,
        &csrf,
        "GET",
        &format!("/api/v2/threads/{thread}/creatorCredits"),
        None,
    )
    .await;
    assert_eq!(
        credits["issues"],
        json!([{"issue_id": ids[0], "creators": [
            {"creator_id": 2, "name": "Amy", "roles": ["inker"]},
            {"creator_id": 1, "name": "Zed", "roles": ["cover", "writer"]},
        ]}])
    );
    let arcs = call(&state, &token, &csrf, "GET", "/api/v2/storyArcGroups", None).await;
    let arcs = arcs["groups"].as_array().unwrap();
    assert_eq!(arcs.len(), 1, "{arcs:?}");
    assert_eq!(arcs[0]["comicvine_arc_id"], 30);
    assert_eq!(arcs[0]["owned_reference_count"], 1);
    let context = call(
        &state,
        &token,
        &csrf,
        "GET",
        &format!("/api/v2/issues/{}/reader-context", ids[1]),
        None,
    )
    .await;
    assert_eq!(context["series"]["identity_source"], "unavailable");
    assert_eq!(context["series"]["canonical_series_id"], Value::Null);
    let context = call(
        &state,
        &token,
        &csrf,
        "GET",
        &format!("/api/v2/issues/{}/reader-context", ids[3]),
        None,
    )
    .await;
    assert_eq!(context["series"]["ratings_count"], 1);
}
