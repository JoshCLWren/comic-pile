//! Shared fixture/helpers for the stop-reading-series HTTP tests (#6744).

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

pub struct Ctx {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub user_id: i32,
    pub _guard: tokio::sync::MutexGuard<'static, ()>,
}

/// `url` comes from `test_support::database_url()` in each test file, so the
/// route DB-test guard sees every file open the real database harness.
pub async fn setup(prefix: &str, url: String) -> Ctx {
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-stop-series-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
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

pub async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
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

pub async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub fn authed(
    method: &str,
    path: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> Request<Body> {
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

pub async fn exec(state: &AppState, sql: &str) {
    state
        .pool
        .get()
        .await
        .unwrap()
        .batch_execute(sql)
        .await
        .unwrap();
}

pub async fn texts(state: &AppState, sql: &str) -> Vec<String> {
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

pub const BP: i32 = 674401;
pub const UXM: i32 = 674402;
pub const USM: i32 = 674403;
pub const ULT: i32 = 674404;
pub const UW: i32 = 674405;
pub const END: i32 = 674406;
pub const TWO: i32 = 674407;
pub const PRIEST: i32 = 674408;
pub const HIST: i32 = 674409;
pub const B_BP: i32 = 674410;
pub const LIST: i32 = 6745301;

pub fn bp_issue(number: i32) -> i32 {
    6744300 + number
}
pub fn uxm_issue(number: i32) -> i32 {
    6744400 + number
}
pub fn usm_issue(number: i32) -> i32 {
    6744500 + number
}
pub fn ult_issue(number: i32) -> i32 {
    6744600 + number
}
pub fn uw_issue(number: i32) -> i32 {
    6744700 + number
}

/// (thread, title, queue position, status, remaining, total, volume, next unread)
type ThreadSeed = (
    i32,
    &'static str,
    i32,
    &'static str,
    i32,
    i32,
    i32,
    Option<i32>,
);

pub async fn seed_ultimate_fixture(ctx: &Ctx, other: i32) {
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
    let threads: [ThreadSeed; 10] = [
        (
            BP,
            "Ultimate Black Panther",
            1,
            "active",
            12,
            24,
            6744201,
            Some(bp_issue(13)),
        ),
        (
            UXM,
            "Ultimate X-Men",
            2,
            "active",
            1,
            13,
            6744202,
            Some(uxm_issue(13)),
        ),
        (
            USM,
            "Ultimate Spider-Man",
            3,
            "active",
            2,
            22,
            6744203,
            Some(usm_issue(21)),
        ),
        (
            ULT,
            "The Ultimates",
            4,
            "active",
            2,
            18,
            6744204,
            Some(ult_issue(17)),
        ),
        (
            UW,
            "Ultimate Wolverine",
            5,
            "active",
            1,
            12,
            6744205,
            Some(uw_issue(12)),
        ),
        (
            END,
            "Ultimate Endgame",
            6,
            "active",
            1,
            1,
            6744206,
            Some(6744801),
        ),
        (
            TWO,
            "Ultimate Universe: Two Years In",
            7,
            "active",
            1,
            1,
            6744207,
            Some(6744901),
        ),
        (
            PRIEST,
            "Black Panther",
            8,
            "active",
            3,
            3,
            6744208,
            Some(6745001),
        ),
        (
            HIST,
            "Ultimate Black Panther (historical)",
            0,
            "completed",
            0,
            2,
            6744201,
            None,
        ),
        (
            B_BP,
            "Ultimate Black Panther",
            1,
            "active",
            3,
            3,
            6744201,
            Some(6745201),
        ),
    ];
    // next_unread_issue_id references issues, so it is linked after they exist.
    let mut next_unread_links = Vec::new();
    for (mapping_id, (thread, title, qp, status, remaining, total, volume, next_unread)) in
        (6745601..).zip(threads)
    {
        let owner = if thread == B_BP { other } else { user };
        if let Some(issue) = next_unread {
            next_unread_links.push((thread, issue));
        }
        exec(
            &ctx.state,
            &format!(
                "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at, total_issues, next_unread_issue_id, reading_progress) \
                 VALUES ({thread}, {owner}, '{title}', {remaining}, {qp}, '{status}', NOW(), {total}, NULL, 'in_progress');\
                 INSERT INTO thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) \
                 VALUES ({mapping_id}, {thread}, {volume}, 'confirmed', 'fixture', NOW(), NOW());"
            ),
        )
        .await;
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
    let links: String = next_unread_links
        .iter()
        .map(|(thread, issue)| {
            format!("UPDATE threads SET next_unread_issue_id = {issue} WHERE id = {thread};")
        })
        .collect();
    exec(&ctx.state, &links).await;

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

pub fn ids(body: &Value, field: &str) -> Vec<i32> {
    body[field]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32)
        .collect()
}
