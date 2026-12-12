#![allow(clippy::unwrap_used, clippy::expect_used)]
//! HTTP regressions for transactional stop-reading-series (#6744).
//!
//! The main fixture mirrors the production walkthrough in the issue: Ultimate
//! Black Panther (12 read/rated, 12 unread #13-#24) sits inside the Ultimate
//! Universe reading order with seven outgoing prerequisites into the other
//! Ultimate series, a completed historical thread shares its volume, #24 is
//! outside the list, and another reader owns the same volume. Stopping the
//! series must bypass the abandoned prerequisites in the canonical evaluator
//! while every other series continues, with history untouched.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup(prefix: &str) -> Ctx {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-stop-series-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!(
        "{prefix}-{}-{}-{}",
        std::process::id(),
        NEXT_CLIENT.fetch_add(1, Ordering::Relaxed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let (token, csrf, user_id) = register_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!("2001:db8::{:x}", NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"username": username, "email": format!("{username}@example.com"), "password": "correct-horse-battery"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|c| c.to_str().ok())
        .find_map(|c| c.strip_prefix("csrf_token="))
        .and_then(|c| c.split(';').next())
        .unwrap_or_else(|| panic!("csrf cookie missing (status {status})"))
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(payload) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        builder.body(Body::from(payload.to_string())).unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

async fn exec(state: &AppState, sql: &str) {
    state
        .pool
        .get()
        .await
        .unwrap()
        .batch_execute(sql)
        .await
        .unwrap();
}

async fn texts(state: &AppState, sql: &str) -> Vec<String> {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query(sql, &[])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect()
}

async fn eligibility(ctx: &Ctx, thread_id: i32) -> (bool, Vec<i32>) {
    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            &format!("/api/v2/threads/{thread_id}/eligibility"),
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let blocked_by = body["blocking_dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|dep| dep["issue_id"].as_i64().map(|id| id as i32))
        .collect();
    (body["is_blocked"].as_bool().unwrap(), blocked_by)
}

const BP: i32 = 674401;
const UXM: i32 = 674402;
const USM: i32 = 674403;
const ULT: i32 = 674404;
const UW: i32 = 674405;
const END: i32 = 674406;
const TWO: i32 = 674407;
const PRIEST: i32 = 674408;
const HIST: i32 = 674409;
const B_BP: i32 = 674410;
const LIST: i32 = 6745301;

fn bp_issue(number: i32) -> i32 {
    6744300 + number
}
fn uxm_issue(number: i32) -> i32 {
    6744400 + number
}
fn usm_issue(number: i32) -> i32 {
    6744500 + number
}
fn ult_issue(number: i32) -> i32 {
    6744600 + number
}
fn uw_issue(number: i32) -> i32 {
    6744700 + number
}

async fn seed_ultimate_fixture(ctx: &Ctx, other: i32) {
    let user = ctx.user_id;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES \
             (6744201,'comicvine','series','4050-156647','{{}}'::json,NOW(),NOW()),\
             (6744202,'comicvine','series','4050-2002','{{}}'::json,NOW(),NOW()),\
             (6744203,'comicvine','series','4050-2003','{{}}'::json,NOW(),NOW()),\
             (6744204,'comicvine','series','4050-2004','{{}}'::json,NOW(),NOW()),\
             (6744205,'comicvine','series','4050-2005','{{}}'::json,NOW(),NOW()),\
             (6744206,'comicvine','series','4050-2006','{{}}'::json,NOW(),NOW()),\
             (6744207,'comicvine','series','4050-2007','{{}}'::json,NOW(),NOW()),\
             (6744208,'comicvine','series','4050-999001','{{}}'::json,NOW(),NOW());\
             INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at) \
             VALUES ({LIST}, {user}, 'Ultimate Universe', 'loose', NOW(), NOW());"
        ),
    )
    .await;
    // (thread, title, queue_position, status, remaining, total, volume_identity, first_unread)
    let threads: [(i32, &str, i32, &str, i32, i32, i32, Option<i32>); 10] = [
        (BP, "Ultimate Black Panther", 1, "active", 12, 24, 6744201, Some(bp_issue(13))),
        (UXM, "Ultimate X-Men", 2, "active", 1, 13, 6744202, Some(uxm_issue(13))),
        (USM, "Ultimate Spider-Man", 3, "active", 2, 22, 6744203, Some(usm_issue(21))),
        (ULT, "The Ultimates", 4, "active", 2, 18, 6744204, Some(ult_issue(17))),
        (UW, "Ultimate Wolverine", 5, "active", 1, 12, 6744205, Some(uw_issue(12))),
        (END, "Ultimate Endgame", 6, "active", 1, 1, 6744206, Some(6744801)),
        (TWO, "Ultimate Universe: Two Years In", 7, "active", 1, 1, 6744207, Some(6744901)),
        (PRIEST, "Black Panther", 8, "active", 3, 3, 6744208, Some(6745001)),
        (HIST, "Ultimate Black Panther (historical)", 0, "completed", 0, 2, 6744201, None),
        (B_BP, "Ultimate Black Panther", 1, "active", 3, 3, 6744201, Some(6745201)),
    ];
    let mut mapping_id = 6745601;
    for (thread, title, qp, status, remaining, total, volume, next_unread) in threads {
        let owner = if thread == B_BP { other } else { user };
        let next_sql = next_unread.map_or("NULL".into(), |id| id.to_string());
        exec(
            &ctx.state,
            &format!(
                "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at, total_issues, issues_remaining, next_unread_issue_id, reading_progress) \
                 VALUES ({thread}, {owner}, '{title}', {remaining}, {qp}, '{status}', NOW(), {total}, {remaining}, {next_sql}, 'in_progress');\
                 INSERT INTO thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) \
                 VALUES ({mapping_id}, {thread}, {volume}, 'confirmed', 'fixture', NOW(), NOW());"
            ),
        )
        .await;
        mapping_id += 1;
    }
    // Issues: BP #1-12 read, #13-24 unread (mirrors the issue walkthrough).
    let mut sql = String::new();
    for n in 1..=24 {
        let status = if n <= 12 { "read" } else { "unread" };
        sql.push_str(&format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES ({}, {BP}, '{n}', '{status}', {n}, NOW());",
            bp_issue(n)
        ));
    }
    for n in 1..=13 {
        let status = if n <= 12 { "read" } else { "unread" };
        sql.push_str(&format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES ({}, {UXM}, '{n}', '{status}', {n}, NOW());",
            uxm_issue(n)
        ));
    }
    for n in 1..=22 {
        let status = if n <= 20 { "read" } else { "unread" };
        sql.push_str(&format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES ({}, {USM}, '{n}', '{status}', {n}, NOW());",
            usm_issue(n)
        ));
    }
    for n in 1..=18 {
        let status = if n <= 16 { "read" } else { "unread" };
        sql.push_str(&format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES ({}, {ULT}, '{n}', '{status}', {n}, NOW());",
            ult_issue(n)
        ));
    }
    for n in 1..=12 {
        let status = if n <= 11 { "read" } else { "unread" };
        sql.push_str(&format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES ({}, {UW}, '{n}', '{status}', {n}, NOW());",
            uw_issue(n)
        ));
    }
    sql.push_str(&format!(
        "INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
         (6744801,{END},'1','unread',1,NOW()),(6744901,{TWO},'1','unread',1,NOW());"
    ));
    for n in 1..=3 {
        sql.push_str(&format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES ({}, {PRIEST}, '{n}', 'unread', {n}, NOW());",
            6745000 + n
        ));
        sql.push_str(&format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES ({}, {B_BP}, '{n}', 'unread', {n}, NOW());",
            6745200 + n
        ));
    }
    for n in 1..=2 {
        sql.push_str(&format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES ({}, {HIST}, '{n}', 'read', {n}, NOW());",
            6745100 + n
        ));
    }
    // Historical ratings on the read BP issues and the completed thread.
    for n in 1..=12 {
        sql.push_str(&format!(
            "INSERT INTO events (id, type, user_id, thread_id, issue_id, rating, issues_read, timestamp) \
             VALUES ({}, 'rate', {user}, {BP}, {}, 4.5, 1, NOW());",
            6745500 + n,
            bp_issue(n)
        ));
    }
    for n in 1..=2 {
        sql.push_str(&format!(
            "INSERT INTO events (id, type, user_id, thread_id, issue_id, rating, issues_read, timestamp) \
             VALUES ({}, 'rate', {user}, {HIST}, {}, 5.0, 1, NOW());",
            6745512 + n,
            6745100 + n
        ));
    }
    exec(&ctx.state, &sql).await;

    // Loose Ultimate Universe order; BP #24 deliberately outside the list.
    let mut entries: Vec<i32> = vec![ult_issue(17)];
    entries.extend((13..=23).map(bp_issue));
    entries.extend([
        uxm_issue(13),
        usm_issue(21),
        ult_issue(18),
        uw_issue(12),
        6744801,
        6744901,
    ]);
    let mut sql = String::new();
    for (index, issue_id) in entries.iter().enumerate() {
        sql.push_str(&format!(
            "INSERT INTO custom_cbl_entries (id, list_id, issue_id, position, created_at, gate, skipped) \
             VALUES ({}, {LIST}, {issue_id}, {}, NOW(), 'none', false);",
            6745401 + index as i32,
            index as i32 + 1
        ));
    }
    // Seven outgoing BP prerequisites (mixed reader/unknown origins), one
    // incoming chain into BP #13, and one genuine remaining-to-remaining edge.
    let deps: [(i32, i32, i32, Option<&str>); 9] = [
        (6745701, bp_issue(13), uxm_issue(13), Some("reader")),
        (6745702, bp_issue(20), usm_issue(21), None),
        (6745703, bp_issue(21), usm_issue(22), Some("reader")),
        (6745704, bp_issue(22), ult_issue(18), Some("reader")),
        (6745705, bp_issue(22), 6744901, Some("reader")),
        (6745706, bp_issue(23), uw_issue(12), None),
        (6745707, bp_issue(24), 6744801, Some("reader")),
        (6745708, ult_issue(17), bp_issue(13), Some("reader")),
        (6745709, usm_issue(21), 6744801, Some("reader")),
    ];
    for (id, source, target, origin) in deps {
        let origin_sql = origin.map_or("NULL".into(), |o| format!("'{o}'"));
        let classification = if origin.is_some() { "'A'" } else { "NULL" };
        sql.push_str(&format!(
            "INSERT INTO dependencies (id, source_issue_id, target_issue_id, origin, classification, provenance, created_at) \
             VALUES ({id}, {source}, {target}, {origin_sql}, {classification}, 'synthetic ultimate order', NOW());"
        ));
    }
    exec(&ctx.state, &sql).await;
}

async fn history_snapshot(ctx: &Ctx) -> Vec<String> {
    let user = ctx.user_id;
    let mut out = texts(
        &ctx.state,
        &format!(
            "SELECT id::text || '|' || type || '|' || COALESCE(issue_id::text,'') || '|' || \
             COALESCE(thread_id::text,'') || '|' || COALESCE(rating::text,'') \
             FROM events WHERE user_id = {user} ORDER BY id"
        ),
    )
    .await;
    out.extend(
        texts(
            &ctx.state,
            &format!(
                "SELECT id::text || '|' || status || '|' || (read_at IS NOT NULL)::text \
                 FROM issues WHERE thread_id IN ({BP}, {HIST}) ORDER BY id"
            ),
        )
        .await,
    );
    out.extend(
        texts(
            &ctx.state,
            "SELECT id::text || '|' || source_issue_id::text || '|' || target_issue_id::text || '|' || \
             COALESCE(origin,'') || '|' || COALESCE(classification,'') || '|' || COALESCE(provenance,'') || '|' || COALESCE(note,'') \
             FROM dependencies ORDER BY id",
        )
        .await,
    );
    out
}

fn ids(body: &Value, field: &str) -> Vec<i32> {
    body[field]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_reading_series_bypasses_bp_and_preserves_everything_else() {
    let ctx = setup("stopseries").await;
    let (b_token, b_csrf, b_user) = register_user(&ctx.state, "stopseries-reader-b").await;
    seed_ultimate_fixture(&ctx, b_user).await;

    let history_before = history_snapshot(&ctx).await;
    let list_order_before = texts(
        &ctx.state,
        &format!("SELECT issue_id::text FROM custom_cbl_entries WHERE list_id = {LIST} ORDER BY position"),
    )
    .await;

    // Before stopping, UXM #13 is blocked solely by BP #13.
    let (blocked, by) = eligibility(&ctx, UXM).await;
    assert!(blocked);
    assert!(by.contains(&bp_issue(13)), "blocked by: {by:?}");

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": BP})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["scope"], "volume");
    assert_eq!(body["provider"], "comicvine");
    assert_eq!(body["external_volume_id"], "156647");
    assert_eq!(body["already_stopped"], false);
    assert_eq!(ids(&body, "affected_thread_ids"), vec![BP, HIST]);
    assert_eq!(ids(&body, "excluded_thread_ids"), vec![BP]);
    assert_eq!(
        ids(&body, "abandoned_issue_ids"),
        (13..=24).map(bp_issue).collect::<Vec<_>>()
    );
    assert_eq!(ids(&body, "affected_list_ids"), vec![LIST]);
    assert_eq!(body["newly_skipped_entry_count"], 11);
    assert_eq!(
        ids(&body, "bypassed_prerequisite_ids"),
        vec![6745701, 6745702, 6745703, 6745704, 6745705, 6745706, 6745707]
    );
    let exclusion_id = body["collection_exclusion_id"].as_i64().unwrap();

    // Durable volume row exists in the release-guard-parseable form; history,
    // dependency rows and list order are byte-identical.
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT id::text FROM collection_exclusions WHERE user_id = {} AND provider = 'comicvine' AND external_volume_id = '156647'", ctx.user_id)
        )
        .await,
        vec![exclusion_id.to_string()]
    );
    assert_eq!(history_snapshot(&ctx).await, history_before);
    let list_order_after = texts(
        &ctx.state,
        &format!("SELECT issue_id::text FROM custom_cbl_entries WHERE list_id = {LIST} ORDER BY position"),
    )
    .await;
    assert_eq!(list_order_after, list_order_before);
    let skipped = texts(
        &ctx.state,
        &format!(
            "SELECT issue_id::text FROM custom_cbl_entries WHERE list_id = {LIST} AND skipped ORDER BY position"
        ),
    )
    .await;
    assert_eq!(
        skipped,
        (13..=23).map(|n| bp_issue(n).to_string()).collect::<Vec<_>>()
    );

    // Queue: BP out and renumbered, completed historical thread untouched,
    // unrelated Priest Black Panther and reader B untouched.
    assert_eq!(
        texts(&ctx.state, &format!("SELECT status || ':' || queue_position::text FROM threads WHERE id = {BP}")).await,
        vec!["excluded:0".to_string()]
    );
    assert_eq!(
        texts(&ctx.state, &format!("SELECT status FROM threads WHERE id = {HIST}")).await,
        vec!["completed".to_string()]
    );
    assert_eq!(
        texts(&ctx.state, &format!("SELECT status FROM threads WHERE id = {B_BP}")).await,
        vec!["active".to_string()]
    );
    assert_eq!(
        texts(&ctx.state, &format!("SELECT count(*)::text FROM collection_exclusions WHERE user_id = {b_user}")).await,
        vec!["0".to_string()]
    );
    let (status, body) = send(
        &ctx.state,
        authed("GET", "/api/v2/threads?page_size=50", &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let active: Vec<i32> = body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap() as i32)
        .collect();
    assert!(!active.contains(&BP), "{active:?}");
    assert!(active.contains(&PRIEST) && active.contains(&UXM), "{active:?}");

    // Bypass semantics: UXM now waits on Ultimates #17 (incoming retained),
    // while USM/UW/Two Years no longer wait on dropped BP issues and
    // Endgame keeps its genuine USM prerequisite.
    let (blocked, by) = eligibility(&ctx, UXM).await;
    assert!(blocked, "UXM must retain incoming Ultimates17 ordering");
    assert_eq!(by, vec![ult_issue(17)], "{by:?}");
    let (blocked, by) = eligibility(&ctx, USM).await;
    assert!(!blocked, "USM blocked by {by:?}");
    let (blocked, _) = eligibility(&ctx, UW).await;
    assert!(!blocked);
    let (blocked, _) = eligibility(&ctx, TWO).await;
    assert!(!blocked);
    let (blocked, by) = eligibility(&ctx, END).await;
    assert!(blocked);
    assert!(by.contains(&usm_issue(21)) && !by.contains(&bp_issue(24)), "{by:?}");
    let (blocked, _) = eligibility(&ctx, PRIEST).await;
    assert!(!blocked);

    // Idempotent repeat: same scope, no new transitions or skips.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": BP})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["already_stopped"], true);
    assert_eq!(body["collection_exclusion_id"], exclusion_id);
    assert!(ids(&body, "excluded_thread_ids").is_empty());
    assert_eq!(body["newly_skipped_entry_count"], 0);
    assert_eq!(history_snapshot(&ctx).await, history_before);

    // Reader B is unaffected by A's stop and cannot stop A's thread.
    let (status, _) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &b_token,
            &b_csrf,
            Some(json!({"thread_id": BP})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Resume restores only BP, removes only its volume row, and preserves
    // the personal list skips exactly as recorded.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:resumeReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": BP})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["removed_scopes"], json!(["volume"]));
    assert_eq!(body["volume_exclusion_retained"], false);
    assert_eq!(body["list_skips_preserved"], true);
    assert_eq!(ids(&body, "restored_thread_ids"), vec![BP]);
    assert_eq!(history_snapshot(&ctx).await, history_before);
    assert_eq!(
        texts(&ctx.state, &format!("SELECT status FROM threads WHERE id = {BP}")).await,
        vec!["active".to_string()]
    );
    assert_eq!(
        texts(&ctx.state, &format!("SELECT count(*)::text FROM collection_exclusions WHERE user_id = {}", ctx.user_id)).await,
        vec!["0".to_string()]
    );
    let (blocked, by) = eligibility(&ctx, UXM).await;
    assert!(blocked && by.contains(&bp_issue(13)), "{by:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ambiguous_and_unmapped_threads_are_handled_safely() {
    let ctx = setup("stopambig").await;
    let user = ctx.user_id;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES \
             (6746101,'comicvine','series','4050-3001','{{}}'::json,NOW(),NOW()),\
             (6746102,'comicvine','series','4050-3002','{{}}'::json,NOW(),NOW());\
             INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at, total_issues) VALUES \
             (674601,{user},'Ambiguous Man',2,1,'active',NOW(),2),\
             (674602,{user},'Unmapped Man',2,2,'active',NOW(),2);\
             INSERT INTO thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) VALUES \
             (6746201,674601,6746101,'confirmed','fixture',NOW(),NOW()),\
             (6746202,674601,6746102,'confirmed','fixture',NOW(),NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             (6746301,674601,'1','unread',1,NOW()),(6746302,674601,'2','unread',2,NOW()),\
             (6746401,674602,'1','unread',1,NOW()),(6746402,674602,'2','unread',2,NOW());"
        ),
    )
    .await;

    // Auto with two confirmed volumes refuses and changes nothing.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 674601})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert!(
        body["detail"].as_str().unwrap().contains("multiple confirmed volumes"),
        "{body:?}"
    );
    assert_eq!(
        texts(&ctx.state, &format!("SELECT count(*)::text FROM collection_exclusions WHERE user_id = {user}")).await,
        vec!["0".to_string()]
    );
    assert_eq!(
        texts(&ctx.state, "SELECT status FROM threads WHERE id = 674601").await,
        vec!["active".to_string()]
    );

    // A caller-supplied volume that matches only one of several is refused.
    let (status, _) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 674601, "comicvine_volume_id": "3001"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Explicit thread scope is exact and safe.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 674601, "scope": "thread"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["scope"], "thread");
    assert!(body["provider"].is_null() && body["external_volume_id"].is_null());
    assert_eq!(ids(&body, "abandoned_issue_ids"), vec![6746301, 6746302]);

    // Unmapped thread falls back to the exact thread scope in auto mode.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 674602})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["scope"], "thread");
    assert_eq!(
        texts(&ctx.state, &format!("SELECT thread_id::text FROM collection_exclusions WHERE user_id = {user} AND thread_id IS NOT NULL ORDER BY thread_id")).await,
        vec!["674601".to_string(), "674602".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_rolls_back_when_bypass_would_create_a_cycle() {
    let ctx = setup("stopcycle").await;
    let user = ctx.user_id;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES \
             (6747101,'comicvine','series','4050-4001','{{}}'::json,NOW(),NOW()),\
             (6747102,'comicvine','series','4050-4002','{{}}'::json,NOW(),NOW()),\
             (6747103,'comicvine','series','4050-4003','{{}}'::json,NOW(),NOW());\
             INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at, total_issues) VALUES \
             (674701,{user},'Cycle X',1,1,'active',NOW(),1),\
             (674702,{user},'Cycle Y',1,2,'active',NOW(),1),\
             (674703,{user},'Cycle Dropped',1,3,'active',NOW(),1);\
             INSERT INTO thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) VALUES \
             (6747201,674701,6747101,'confirmed','fixture',NOW(),NOW()),\
             (6747202,674702,6747102,'confirmed','fixture',NOW(),NOW()),\
             (6747203,674703,6747103,'confirmed','fixture',NOW(),NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             (6747301,674701,'1','unread',1,NOW()),\
             (6747401,674702,'1','unread',1,NOW()),\
             (6747501,674703,'1','unread',1,NOW());\
             INSERT INTO dependencies (id, source_issue_id, target_issue_id, origin, classification, provenance, created_at) VALUES \
             (6747601,6747301,6747501,'reader','A','fixture',NOW()),\
             (6747602,6747501,6747401,'reader','A','fixture',NOW()),\
             (6747603,6747401,6747301,'reader','A','fixture',NOW());"
        ),
    )
    .await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 674703})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert!(
        body["detail"].as_str().unwrap().contains("cycle"),
        "{body:?}"
    );
    // Nothing was written: no exclusion row, dropped thread still active.
    assert_eq!(
        texts(&ctx.state, &format!("SELECT count(*)::text FROM collection_exclusions WHERE user_id = {user}")).await,
        vec!["0".to_string()]
    );
    assert_eq!(
        texts(&ctx.state, "SELECT status FROM threads WHERE id = 674703").await,
        vec!["active".to_string()]
    );
}
