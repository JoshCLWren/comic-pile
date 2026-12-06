#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6315: CBL adoption commit rebuilds reading_plan_issues from nodes_json.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";
const MIRROR_SOURCE_PATH: &str =
    "/mnt/bigdata/CBL-ReadingLists/DC/Mister Miracle (1989)/Mister Miracle.cbl";
const ISSUE_ID: &str = "4000-123";
const VOLUME_ID: &str = "4050-9";

async fn setup() -> (
    Arc<AppState>,
    String,
    String,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => {
                Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into())
            }
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;

    let (token, csrf) = create_test_user(&state, "issue-identity-6315").await;
    seed_catalog(&state).await;
    (state, token, csrf, guard)
}

fn mint_test_token(username: &str, jti: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key = jsonwebtoken::EncodingKey::from_secret(
        comicpile_roll_service::test_support::TEST_JWT_SECRET.as_bytes(),
    )
    .unwrap();
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({"sub": username, "jti": jti, "type": "access", "exp": now + 3600}),
        &key,
    )
    .unwrap()
}

async fn create_test_user(state: &Arc<AppState>, label: &str) -> (String, String) {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
        &[&username],
    )
    .await
    .unwrap();
    let token = mint_test_token(&username, &format!("jti-{suffix}"));
    let csrf = format!("csrf-{suffix}");
    (token, csrf)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

async fn post_json(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

async fn seed_catalog(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (1, '{MIRROR_REPOSITORY}', 'rev-1', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (1, 1, '{MIRROR_SOURCE_PATH}', 'Mister Miracle 1989', 5, 'h-mm', 'rev-1', TRUE, NOW(), NOW()),
          (2, 1, 'DC/JLI/JLI.cbl', 'JLI', 10, 'h-jli', 'rev-1', TRUE, NOW(), NOW()),
          (3, 1, 'DC/Archived/Dead.cbl', 'Archived', 1, 'h-dead', 'rev-1', FALSE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (1, 'comicvine', 'issue', '{ISSUE_ID}', '{{}}'::json, NOW(), NOW()),
          (2, 'comicvine', 'series', '{VOLUME_ID}', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (1, 1, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW()),
          (2, 1, 1, 'Mister Miracle', '2', 1989, 1989, 1, 2, NOW()),
          (3, 2, 0, 'Justice League', '1', 1987, NULL, NULL, NULL, NOW());
        "#
    ))
    .await
    .unwrap();
}

#[tokio::test]
async fn adoption_commit_rebuilds_reading_plan_issues_membership_6315() {
    let (state, token, csrf, _guard) = setup().await;

    // Resolve authenticated user id.
    let (status, me) = get(&state, &token, "/api/v2/auth/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    let user_id = me["id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    // Seed an owned thread+issue mapped to the ComicVine issue used by source entries.
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES (920, {user_id}, 'Owned Mister Miracle', 1, 1, 'active', 2, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (9201, 920, '1', 0, 'unread', NOW()),
               (9202, 920, '2', 1, 'unread', NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        SELECT 9201, ei.id, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()
        FROM external_identities ei
        WHERE ei.provider = 'comicvine' AND ei.entity_type = 'issue' AND ei.external_id = '{ISSUE_ID}';
        "#
    ))
    .await
    .unwrap();
    drop(conn);

    // Commit adoption for list 1 (Mister Miracle 1989).
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [
                {"cbl_position": 0, "decision": "include"}
            ],
            "content_hash": "h-mm",
            "revision_sha": "rev-1"
        }),
    )
    .await;
    assert!(
        status == StatusCode::CREATED || status == StatusCode::OK,
        "{status} {body}"
    );
    let plan_id = body["id"].as_i64().expect("plan id") as i32;
    assert!(plan_id > 0, "{body}");

    let conn = state.pool.get().await.unwrap();
    // 1) custom_cbl_entries populated for the canonical reading list
    let source_row = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM reading_plan_sources
             WHERE plan_id = $1 AND custom_cbl_list_id IS NOT NULL
             ORDER BY id DESC LIMIT 1",
            &[&plan_id],
        )
        .await
        .unwrap();
    let list_id: i32 = source_row.get(0);
    assert!(list_id > 0, "canonical reading list must be created");

    let entry_issue_ids: Vec<i32> = conn
        .query(
            "SELECT issue_id FROM custom_cbl_entries WHERE list_id = $1 ORDER BY position",
            &[&list_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert!(
        entry_issue_ids.contains(&9201),
        "expected the adopted issue 9201 in custom_cbl_entries, got {entry_issue_ids:?}"
    );

    // 2) nodes_json has issue nodes (retained/merged)
    let nodes_json_str: String = conn
        .query_one(
            "SELECT nodes_json::text FROM continuity_plans WHERE id = $1",
            &[&plan_id],
        )
        .await
        .unwrap()
        .get(0);
    let nodes_json: Value = serde_json::from_str(&nodes_json_str).unwrap();
    let nodes_arr = nodes_json.as_array().expect("nodes_json should be array");
    let mut issue_node_ids: Vec<i32> = nodes_arr
        .iter()
        .filter(|n| n.get("node_type").and_then(|v| v.as_str()) == Some("issue"))
        .filter_map(|n| n.get("ref_id").and_then(Value::as_i64))
        .map(|id| id as i32)
        .collect();
    assert!(
        issue_node_ids.contains(&9201),
        "expected the adopted issue 9201 in nodes_json, got {issue_node_ids:?}; nodes={nodes_json}"
    );
    issue_node_ids.sort_unstable();
    issue_node_ids.dedup();

    // 3) reading_plan_issues membership is populated for the adopted plan and
    // mirrors the authored issue nodes exactly (one row per issue).
    let mut rpi_issue_ids: Vec<i32> = conn
        .query(
            "SELECT issue_id FROM reading_plan_issues WHERE plan_id = $1 ORDER BY display_position",
            &[&plan_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert!(
        rpi_issue_ids.contains(&9201),
        "expected membership for the adopted issue 9201, got {rpi_issue_ids:?}"
    );
    rpi_issue_ids.sort_unstable();
    assert_eq!(
        rpi_issue_ids, issue_node_ids,
        "reading_plan_issues must mirror the issue nodes in nodes_json"
    );

    // Membership preserves each node's occurrence identity, not just its issue
    // id, so reader/recovery paths can resolve the row back to the authored
    // node. Mirror the rebuild's rule: first issue node wins per issue id and a
    // missing/empty node id falls back to release-<issue_id>.
    let mut expected_membership: Vec<(i32, String)> = Vec::new();
    let mut seen_issue_ids = std::collections::HashSet::new();
    for node in nodes_arr {
        if node.get("node_type").and_then(Value::as_str) != Some("issue") {
            continue;
        }
        let Some(ref_id) = node.get("ref_id").and_then(Value::as_i64) else {
            continue;
        };
        let issue_id = ref_id as i32;
        if issue_id <= 0 || !seen_issue_ids.insert(issue_id) {
            continue;
        }
        let occurrence_id = node
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("release-{issue_id}"));
        expected_membership.push((issue_id, occurrence_id));
    }
    expected_membership.sort_unstable();

    let mut actual_membership: Vec<(i32, String)> = conn
        .query(
            "SELECT issue_id, occurrence_id FROM reading_plan_issues WHERE plan_id = $1",
            &[&plan_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    actual_membership.sort_unstable();

    assert_eq!(
        actual_membership, expected_membership,
        "reading_plan_issues must mirror nodes_json issue ids and occurrence ids"
    );
}
