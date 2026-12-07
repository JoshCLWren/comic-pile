//! TEMPORARY factory probe (not part of the PR): observe head behavior for
//! #5434 acceptance A41 / A44 / A64. Prints observed statuses and rows.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const PREVIEW_URI: &str = "/api/v2/seriesMappings:preview";
const COMMIT_URI: &str = "/api/v2/series-mapping-commits";

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    thread_id: i32,
    issue_ids: Vec<i32>,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn create_reader(state: &Arc<AppState>, label: &str) -> (String, String, i32) {
    let username = format!("{label}-{}-{}", std::process::id(), unique_suffix());
    let connection = state.pool.get().await.unwrap();
    connection
        .execute(
            "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
            &[&username],
        )
        .await
        .unwrap();
    let user_id: i32 = connection
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key =
        jsonwebtoken::EncodingKey::from_secret(test_support::TEST_JWT_SECRET.as_bytes()).unwrap();
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({"sub": username, "jti": format!("jti-{}", unique_suffix()),
                "type": "access", "exp": now + 3600}),
        &key,
    )
    .unwrap();
    (token, format!("csrf-{}", unique_suffix()), user_id)
}

async fn seed_thread(
    state: &Arc<AppState>,
    user_id: i32,
    title: &str,
    numbers: &[&str],
) -> (i32, Vec<i32>) {
    let connection = state.pool.get().await.unwrap();
    let thread_id: i32 = connection
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 0, 1, 'active', '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &title],
        )
        .await
        .unwrap()
        .get(0);
    let mut ids = Vec::new();
    for (index, number) in numbers.iter().enumerate() {
        let label = (*number).to_string();
        let position = index as i32 + 1;
        let issue_id: i32 = connection
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, $2, $3, 'unread', NOW()) RETURNING id",
                &[&thread_id, &label, &position],
            )
            .await
            .unwrap()
            .get(0);
        ids.push(issue_id);
    }
    (thread_id, ids)
}

async fn setup(label: &str, title: &str, numbers: &[&str]) -> Ctx {
    let state = test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let (token, csrf, user_id) = create_reader(&state, label).await;
    let (thread_id, issue_ids) = seed_thread(&state, user_id, title, numbers).await;
    Ctx { state, token, csrf, thread_id, issue_ids, _guard: guard }
}

async fn post_json(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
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
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 8 * 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn volume_fixture(id: &str, name: &str, count: i32) -> Value {
    json!({"id": id, "name": name, "publisher": {"name": "Marvel"},
           "start_year": 1991, "count_of_issues": count,
           "site_detail_url": format!("https://comicvine.example/volume/{id}/"), "image": null})
}

fn roster_entry(id: &str, number: &str, provider_id: i64) -> Value {
    json!({"issue_id": provider_id, "issue_number": number,
           "title": format!("Issue {number}"), "thread_id": null, "thread_title": null,
           "current_mapping_status": "unresolved", "provider": "comicvine",
           "external_id": format!("{id}-issue-{number}"), "classification": "unresolved",
           "_roster_only": true,
           "_provider_metadata": {"name": format!("Issue {number}"),
                                  "issue_number": number,
                                  "image": {"medium_url":
                                           format!("https://comicvine.example/{id}/{number}.jpg")}}})
}

fn selected_rows(body: &Value) -> Vec<String> {
    body["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .filter(|r| r["default_selected"] == json!(true))
        .map(|r| r["row_id"].as_str().unwrap().to_owned())
        .collect()
}

/// A41: explicit selection of a deliberately different local alias.
#[tokio::test]
async fn probe_a41_explicit_selection_of_alias_volume() {
    let ctx = setup("probe-a41", "My X-Men reading run", &["1", "2", "3"]).await;
    let volume = "4050-probe-a41";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "X-Men", 3),
        vec![
            roster_entry(volume, "1", 700_001),
            roster_entry(volume, "2", 700_002),
            roster_entry(volume, "3", 700_003),
        ],
    );
    let (status, body) = post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        PREVIEW_URI,
        json!({"origin_issue_id": ctx.issue_ids[0], "provider": "comicvine",
               "provider_series_external_id": volume, "scope_mode": "queue_thread_bootstrap"}),
    )
    .await;
    println!(
        "A41 scope_status={} basis={:?} safe_exact_match={} token_present={}",
        body["scope"]["status"],
        body["scope"]["basis"],
        body["counts"]["safe_exact_match"],
        body["preview_token"].is_string()
    );
    if let Some(token) = body["preview_token"].as_str() {
        let approved = selected_rows(&body);
        let (cstatus, committed) = post_json(
            &ctx.state,
            &ctx.token,
            &ctx.csrf,
            COMMIT_URI,
            json!({"preview_token": token, "idempotency_key": "probe-a41", "approved_row_ids": approved}),
        )
        .await;
        println!("A41 commit_status={cstatus} confirmed={:?}", committed["confirmed_issue_ids"]);
    }
    test_support::clear_test_volume_roster(volume);
}

/// A44: an unapproved row added after preview must not invalidate approval.
#[tokio::test]
async fn probe_a44_unapproved_row_added_before_commit() {
    let ctx = setup("probe-a44", "Probe A44", &["1", "1/2", "2"]).await;
    let volume = "4050-probe-a44";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "Probe A44", 2),
        vec![roster_entry(volume, "1", 701_001), roster_entry(volume, "2", 701_002)],
    );
    let (status, body) = post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        PREVIEW_URI,
        json!({"origin_issue_id": ctx.issue_ids[0], "provider": "comicvine",
               "provider_series_external_id": volume, "scope_mode": "queue_thread_bootstrap"}),
    )
    .await;
    println!(
        "A44 preview status={status} safe={} unresolved={}",
        body["counts"]["safe_exact_match"], body["counts"]["unresolved"]
    );
    let token = body["preview_token"].as_str().unwrap().to_owned();
    let approved = selected_rows(&body);
    // Unapproved, unrelated change: a brand-new unread issue joins the thread.
    {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .execute(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, '4', 4, 'unread', NOW())",
                &[&ctx.thread_id],
            )
            .await
            .unwrap();
    }
    let (cstatus, committed) = post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        COMMIT_URI,
        json!({"preview_token": token, "idempotency_key": "probe-a44", "approved_row_ids": approved}),
    )
    .await;
    println!(
        "A44 commit_status={cstatus} confirmed={:?} detail={:?}",
        committed["confirmed_issue_ids"], committed["detail"]
    );
    test_support::clear_test_volume_roster(volume);
}

/// A63/A64: the one-shot #1 confirmed to another volume must not become an
/// error row, and the regular #1 must stay committable.
#[tokio::test]
async fn probe_a63_duplicate_number_one_across_volumes() {
    let ctx = setup("probe-a63", "X-Men — Legacy", &["1", "2", "1/2", "Annual 1"]).await;
    let volume_a = "4050-probe-a63-a";
    test_support::install_test_volume_roster(
        volume_a,
        volume_fixture(volume_a, "X-Men Legacy", 2),
        vec![roster_entry(volume_a, "1", 703_001), roster_entry(volume_a, "2", 703_002)],
    );
    let volume_d = "4050-probe-a63-d";
    let one_shot_id: i32 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, '1', 5, 'unread', NOW()) RETURNING id",
                &[&ctx.thread_id],
            )
            .await
            .unwrap()
            .get(0)
    };
    {
        let connection = ctx.state.pool.get().await.unwrap();
        let identity_id: i32 = connection
            .query_one(
                "INSERT INTO external_identities (provider, entity_type, external_id,
                                                  metadata_json, created_at, updated_at)
                 VALUES ('comicvine', 'issue', $1, '{}'::jsonb, NOW(), NOW())
                 ON CONFLICT (provider, entity_type, external_id) DO UPDATE SET updated_at = NOW()
                 RETURNING id",
                &[&format!("{volume_d}-issue-1")],
            )
            .await
            .unwrap()
            .get(0);
        connection
            .execute(
                "INSERT INTO issue_external_identity_mappings
                 (issue_id, external_identity_id, status, evidence_source, confidence,
                  created_at, updated_at, evidence_json)
                 VALUES ($1, $2, 'confirmed', 'manual', 1.0, NOW(), NOW(), '{}'::json)
                 ON CONFLICT (issue_id, external_identity_id) DO UPDATE SET status = 'confirmed'",
                &[&one_shot_id, &identity_id],
            )
            .await
            .unwrap();
    }
    let (status, body) = post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        PREVIEW_URI,
        json!({"origin_issue_id": ctx.issue_ids[0], "provider": "comicvine",
               "provider_series_external_id": volume_a, "scope_mode": "queue_thread_bootstrap"}),
    )
    .await;
    println!(
        "A63 preview status={} scope={:?} counts={:?}",
        status, body["scope"]["status"], body["counts"]
    );
    for row in body["rows"].as_array().unwrap_or(&Vec::new()) {
        println!(
            "A63 row issue={:?} number={:?} classification={:?} selected={:?} external={:?}",
            row["issue_id"], row["issue_number"], row["classification"], row["default_selected"],
            row["external_id"]
        );
    }
    if let Some(token) = body["preview_token"].as_str() {
        let approved = selected_rows(&body);
        println!("A63 approved_count={} approved={approved:?}", approved.len());
        if !approved.is_empty() {
            let (cstatus, committed) = post_json(
                &ctx.state,
                &ctx.token,
                &ctx.csrf,
                COMMIT_URI,
                json!({"preview_token": token, "idempotency_key": "probe-a63",
                       "approved_row_ids": approved}),
            )
            .await;
            println!(
                "A63 commit_status={cstatus} confirmed={:?} needs_review={:?}",
                committed["confirmed_issue_ids"], committed["needs_review_issue_ids"]
            );
        }
    }
    let preserved: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings m
                 JOIN external_identities e ON e.id = m.external_identity_id
                 WHERE m.issue_id = $1 AND m.status = 'confirmed' AND e.external_id = $2",
                &[&one_shot_id, &format!("{volume_d}-issue-1")],
            )
            .await
            .unwrap()
            .get(0)
    };
    println!("A63 one-shot #1 mapping preserved={preserved}");
    test_support::clear_test_volume_roster(volume_a);
}

/// A64/A62: reopen volume A after half/one-shot issues were mapped to B and D.
#[tokio::test]
async fn probe_a64_mixed_volumes_reopen_volume_a() {
    let ctx = setup("probe-a64", "X-Men — Legacy", &["1", "2", "1/2"]).await;
    let volume_a = "4050-probe-a64-a";
    test_support::install_test_volume_roster(
        volume_a,
        volume_fixture(volume_a, "X-Men Legacy", 2),
        vec![roster_entry(volume_a, "1", 702_001), roster_entry(volume_a, "2", 702_002)],
    );
    // Seed already-confirmed mappings of the other issues to other volumes
    // (the mixed-volume thread of A58-A64): the half issue to volume B and an
    // annual to volume C.
    let volume_b = "4050-probe-a64-b";
    let volume_c = "4050-probe-a64-c";
    let annual_issue_id: i32 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, 'Annual 1', 4, 'unread', NOW()) RETURNING id",
                &[&ctx.thread_id],
            )
            .await
            .unwrap()
            .get(0)
    };
    {
        let connection = ctx.state.pool.get().await.unwrap();
        for (issue_id, external_id) in [
            (ctx.issue_ids[2], format!("{volume_b}-issue-1/2")),
            (annual_issue_id, format!("{volume_c}-issue-annual-1")),
        ] {
            let identity_id: i32 = connection
                .query_one(
                    "INSERT INTO external_identities (provider, entity_type, external_id,
                                                      metadata_json, created_at, updated_at)
                     VALUES ('comicvine', 'issue', $1, '{}'::jsonb, NOW(), NOW())
                     ON CONFLICT (provider, entity_type, external_id)
                       DO UPDATE SET updated_at = NOW()
                     RETURNING id",
                    &[&external_id],
                )
                .await
                .unwrap()
                .get(0);
            connection
                .execute(
                    "INSERT INTO issue_external_identity_mappings
                     (issue_id, external_identity_id, status, evidence_source, confidence,
                      created_at, updated_at, evidence_json)
                     VALUES ($1, $2, 'confirmed', 'manual', 1.0, NOW(), NOW(), '{}'::json)
                     ON CONFLICT (issue_id, external_identity_id)
                       DO UPDATE SET status = 'confirmed'",
                    &[&issue_id, &identity_id],
                )
                .await
                .unwrap();
        }
    }
    let (status, body) = post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        PREVIEW_URI,
        json!({"origin_issue_id": ctx.issue_ids[0], "provider": "comicvine",
               "provider_series_external_id": volume_a, "scope_mode": "queue_thread_bootstrap"}),
    )
    .await;
    println!(
        "A64 preview status={} scope={:?} counts={:?}",
        status, body["scope"]["status"], body["counts"]
    );
    for row in body["rows"].as_array().unwrap_or(&Vec::new()) {
        println!(
            "A64 row issue={:?} number={:?} classification={:?} selected={:?} external={:?}",
            row["issue_id"], row["issue_number"], row["classification"], row["default_selected"],
            row["external_id"]
        );
    }
    if let Some(token) = body["preview_token"].as_str() {
        let approved = selected_rows(&body);
        println!("A64 approved_count={}", approved.len());
        if !approved.is_empty() {
            let (cstatus, committed) = post_json(
                &ctx.state,
                &ctx.token,
                &ctx.csrf,
                COMMIT_URI,
                json!({"preview_token": token, "idempotency_key": "probe-a64",
                       "approved_row_ids": approved}),
            )
            .await;
            println!(
                "A64 commit_status={cstatus} confirmed={:?} needs_review={:?} detail={:?}",
                committed["confirmed_issue_ids"], committed["needs_review_issue_ids"],
                committed["detail"]
            );
        }
    }
    let preserved: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings m
                 JOIN external_identities e ON e.id = m.external_identity_id
                 WHERE m.issue_id = $1 AND m.status = 'confirmed'
                   AND e.external_id = $2",
                &[&ctx.issue_ids[2], &format!("{volume_b}-issue-1/2")],
            )
            .await
            .unwrap()
            .get(0)
    };
    println!("A64 sibling half mapping preserved={preserved}");
    test_support::clear_test_volume_roster(volume_a);
}