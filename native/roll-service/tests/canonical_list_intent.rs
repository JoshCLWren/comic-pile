#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #4255 closure-critical verification: the canonical Reading List is the sole
//! execution authority and Plan-to-List association is explicit, owner-scoped
//! evidence — never a name or membership-overlap inference.
//!
//! Every test runs the mounted Rust router against a disposable PostgreSQL
//! database loaded from the canonical migrations. The fixtures are synthetic:
//! no production data, external service or compatibility projection is used.
//!
//! Covered contract:
//! * two identically named owned lists with identical membership;
//! * a foreign-owner list with a matching name and issue IDs;
//! * a missing/dangling link;
//! * a correct explicitly linked owned list;
//! * canonical membership/order/strict-loose/frontier/blockers;
//! * CBL source provenance, crossovers/holds and retained subscriptions;
//! * unchanged collection, progress, ratings and history after reads;
//! * the historical JSA #26360 Plan-only issue is evidence, not authority.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

const PASSWORD: &str = "correct-horse-battery";
static NEXT_IP: AtomicU16 = AtomicU16::new(300);

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            "OPTION_E_ENABLED" => Some("true".into()),
            "OPTION_E_APPROVED_PREVIEW" => Some("issue-4255-verification".into()),
            _ => None,
        })
        .expect("canonical test config"),
    ))
}

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value, Vec<String>) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect::<Vec<_>>();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body, cookies)
}

fn cookie_value(cookies: &[String], name: &str) -> Option<String> {
    cookies.iter().find_map(|cookie| {
        cookie
            .strip_prefix(&format!("{name}="))
            .and_then(|rest| rest.split(';').next())
            .map(str::to_owned)
    })
}

async fn register(state: &Arc<AppState>, label: &str) -> (String, String, i32) {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let (status, body, cookies) = send(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", format!("198.51.100.{ip}"))
            .body(Body::from(
                json!({
                    "username": username,
                    "email": format!("{username}@example.com"),
                    "password": PASSWORD,
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let csrf = cookie_value(&cookies, "csrf_token").expect("csrf cookie");
    let conn = state.pool.get().await.unwrap();
    let user_id: i32 = conn
        .query_one("SELECT id FROM users WHERE username=$1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

async fn authed(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let (status, value, _) = send(
        state,
        builder
            .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
            .unwrap(),
    )
    .await;
    (status, value)
}

async fn get(state: &Arc<AppState>, token: &str, csrf: &str, uri: &str) -> (StatusCode, Value) {
    authed(state, "GET", uri, token, csrf, None).await
}

async fn insert_user(state: &Arc<AppState>, label: &str) -> i32 {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "INSERT INTO users (username, created_at) VALUES ($1, NOW()) RETURNING id",
        &[&username],
    )
    .await
    .unwrap()
    .get(0)
}

/// Returns `(thread_id, issue ids in persisted position order)`.
async fn seed_series(
    state: &Arc<AppState>,
    owner: i32,
    title: &str,
    queue: i32,
    numbers: &[&str],
) -> (i32, Vec<i32>) {
    let conn = state.pool.get().await.unwrap();
    let thread: i32 = conn
        .query_one(
            "INSERT INTO threads
               (title, format, issues_remaining, queue_position, status, user_id, created_at)
             VALUES ($1,'comic',0,$2,'active',$3,NOW()) RETURNING id",
            &[&title, &queue, &owner],
        )
        .await
        .unwrap()
        .get(0);
    let mut ids = Vec::new();
    for (position, number) in numbers.iter().enumerate() {
        ids.push(
            conn.query_one(
                "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
                 VALUES ($1,$2,'unread',NOW(),$3) RETURNING id",
                &[&thread, number, &(position as i32 + 1)],
            )
            .await
            .unwrap()
            .get::<_, i32>(0),
        );
    }
    (thread, ids)
}

/// `(issue_id, gate)` entries are inserted in slice order as list positions.
async fn seed_list(
    state: &Arc<AppState>,
    owner: i32,
    name: &str,
    mode: &str,
    entries: &[(i32, &str)],
) -> i32 {
    let conn = state.pool.get().await.unwrap();
    let list_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
             VALUES ($1,$2,$3,NOW(),NOW()) RETURNING id",
            &[&owner, &name, &mode],
        )
        .await
        .unwrap()
        .get(0);
    for (position, (issue_id, gate)) in entries.iter().enumerate() {
        conn.execute(
            "INSERT INTO custom_cbl_entries
               (list_id, issue_id, position, created_at, gate, skipped)
             VALUES ($1,$2,$3,NOW(),$4,false)",
            &[&list_id, issue_id, &(position as i32), gate],
        )
        .await
        .unwrap();
    }
    list_id
}

async fn create_plan(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    name: &str,
    ordering_mode: &str,
    nodes: Value,
) -> i32 {
    let (status, body) = authed(
        state,
        "POST",
        "/api/v2/continuity-plans/",
        token,
        csrf,
        Some(json!({
            "name": name,
            "ordering_mode": ordering_mode,
            "lanes": [{"id": "main", "name": "Main", "order": 0}],
            "nodes": nodes,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_i64().unwrap() as i32
}

async fn link_plan(
    state: &Arc<AppState>,
    plan_id: i32,
    list_id: Option<i32>,
    raw_path: Option<String>,
    provenance: bool,
) {
    let raw = raw_path.unwrap_or_else(|| match list_id {
        Some(id) => format!("custom-cbl:{id}"),
        None => "custom-cbl:removed".to_string(),
    });
    let conn = state.pool.get().await.unwrap();
    if provenance {
        conn.execute(
            "INSERT INTO reading_plan_sources
               (plan_id, raw_source_path, repository, source_path, revision_sha,
                content_hash, custom_cbl_list_id, adopted_at, recorded_at)
             VALUES ($1,$2,'JoshCLWren/CBL-ReadingLists','DC/JSA/JSA.cbl',
                     '4255-revision','4255-content-hash',$3, NOW(), NOW())",
            &[&plan_id, &raw, &list_id],
        )
        .await
        .unwrap();
    } else {
        conn.execute(
            "INSERT INTO reading_plan_sources
               (plan_id, raw_source_path, custom_cbl_list_id, recorded_at)
             VALUES ($1,$2,$3,NOW())",
            &[&plan_id, &raw, &list_id],
        )
        .await
        .unwrap();
    }
}

fn plan_nodes(issue_ids: &[i32]) -> Value {
    Value::Array(
        issue_ids
            .iter()
            .enumerate()
            .map(|(position, issue_id)| {
                json!({
                    "id": format!("n{position}"),
                    "node_type": "issue",
                    "ref_id": issue_id,
                    "lane_id": "main",
                    "position": position as i32,
                })
            })
            .collect(),
    )
}

fn issue_ids(reader: &Value) -> Vec<i64> {
    reader["lanes"][0]["issues"]
        .as_array()
        .unwrap_or_else(|| panic!("reader has no lanes: {reader}"))
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect()
}

fn list_entry_ids(reader: &Value) -> Vec<i64> {
    reader["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("reader has no entries: {reader}"))
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect()
}

fn detail(body: &Value) -> String {
    body.get("detail")
        .map(Value::to_string)
        .unwrap_or_else(|| body.to_string())
}

/// Historical JSA #26360: two owned lists with the same name and the exact same
/// membership must never make the Plan reader pick an editor or execution
/// authority. Two explicit links are ambiguous and fail closed.
#[tokio::test]
async fn same_name_lists_with_identical_membership_are_ambiguous() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "cpi-same-name").await;
    let (_, issues) = seed_series(&state, owner, "JSA", 1, &["1", "2"]).await;
    let entries = [(issues[0], "none"), (issues[1], "hold")];
    let first = seed_list(&state, owner, "JSA", "strict", &entries).await;
    let second = seed_list(&state, owner, "JSA", "strict", &entries).await;
    let plan = create_plan(
        &state,
        &token,
        &csrf,
        "JSA Plan",
        "strict_sequential",
        plan_nodes(&issues),
    )
    .await;
    link_plan(&state, plan, Some(first), None, false).await;
    link_plan(&state, plan, Some(second), None, false).await;

    let (status, body) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/continuity-plans/{plan}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        detail(&body).contains("Ambiguous Reading List association"),
        "{body}"
    );
    assert!(
        body.get("lanes").is_none(),
        "an ambiguous association must publish no execution authority: {body}"
    );

    // The lists themselves remain readable by explicit ID; ambiguity never
    // transfers authority to the Plan reader or repairs the association.
    for list in [first, second] {
        let (status, reader) = get(
            &state,
            &token,
            &csrf,
            &format!("/api/v2/reading-lists/{list}/reader"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{reader}");
        assert_eq!(
            list_entry_ids(&reader),
            vec![issues[0] as i64, issues[1] as i64],
            "{reader}"
        );
    }
    let conn = state.pool.get().await.unwrap();
    let links: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM reading_plan_sources WHERE plan_id=$1",
            &[&plan],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(links, 2, "verification must not rewrite provenance");
}

/// A foreign-owner list with a matching name and issue IDs is never an editor
/// or execution authority, and an owned same-name list is never inferred.
#[tokio::test]
async fn foreign_owner_list_with_matching_name_and_issues_is_not_authority() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "cpi-foreign-owner").await;
    let foreign = insert_user(&state, "cpi-foreign-list-owner").await;
    let (_, issues) = seed_series(&state, owner, "JSA", 1, &["1", "2"]).await;
    seed_series(&state, foreign, "JSA", 2, &["1", "2"]).await;
    let owned_list = seed_list(
        &state,
        owner,
        "JSA",
        "loose",
        &[(issues[0], "none"), (issues[1], "none")],
    )
    .await;
    // The foreign row points at the owner's exact issue IDs: only explicit
    // ownership, not a name/overlap match, may decide authority.
    let foreign_list = seed_list(
        &state,
        foreign,
        "JSA",
        "loose",
        &[(issues[0], "none"), (issues[1], "none")],
    )
    .await;
    let plan = create_plan(
        &state,
        &token,
        &csrf,
        "JSA Plan",
        "informational",
        plan_nodes(&issues),
    )
    .await;
    link_plan(&state, plan, Some(foreign_list), None, false).await;

    let (status, body) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/continuity-plans/{plan}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        detail(&body).contains("no linked authoritative Reading List"),
        "{body}"
    );

    // The owned same-name list exists, but no inference may select it.
    let (status, owned_reader) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/{owned_list}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{owned_reader}");
    let (status, foreign_reader) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/{foreign_list}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_reader}");
}

/// A removed list leaves immutable `custom-cbl:<id>` provenance with a NULL FK.
/// Recovery is required even when a same-name owned list could be guessed.
#[tokio::test]
async fn dangling_link_requires_recovery_without_name_fallback() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "cpi-dangling").await;
    let (_, issues) = seed_series(&state, owner, "JSA", 1, &["1", "2"]).await;
    seed_list(
        &state,
        owner,
        "JSA",
        "loose",
        &[(issues[0], "none"), (issues[1], "none")],
    )
    .await;
    let plan = create_plan(
        &state,
        &token,
        &csrf,
        "JSA Plan",
        "informational",
        plan_nodes(&issues),
    )
    .await;
    link_plan(
        &state,
        plan,
        None,
        Some("custom-cbl:42559999".to_string()),
        false,
    )
    .await;

    let (status, body) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/continuity-plans/{plan}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(detail(&body).contains("Open recovery to relink"), "{body}");
    assert!(body.get("lanes").is_none(), "{body}");
}

/// Correct explicit link: the owned List is the only authority. The historical
/// JSA #26360 Plan-only issue stays as Plan provenance and is never copied into
/// the reader, and CBL provenance survives independently of Plan membership.
#[tokio::test]
async fn explicit_owned_list_link_is_authority_and_plan_only_issue_is_not_copied() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "cpi-explicit").await;
    let (_, authority) = seed_series(&state, owner, "JSA", 1, &["1", "2"]).await;
    let (_, crossover) = seed_series(&state, owner, "Crossover", 2, &["1"]).await;
    let (_, plan_only) = seed_series(&state, owner, "JSA Plan Only", 3, &["26360"]).await;
    let entries = [
        (authority[0], "none"),
        (authority[1], "none"),
        (crossover[0], "hold"),
    ];
    let list = seed_list(&state, owner, "Authoritative JSA", "strict", &entries).await;
    let mut nodes = plan_nodes(&authority);
    nodes.as_array_mut().unwrap().push(json!({
        "id": "plan-only-26360",
        "node_type": "issue",
        "ref_id": plan_only[0],
        "lane_id": "main",
        "position": authority.len() as i32,
    }));
    let plan = create_plan(
        &state,
        &token,
        &csrf,
        "JSA Plan",
        "strict_sequential",
        nodes,
    )
    .await;
    link_plan(&state, plan, Some(list), None, true).await;

    let (status, reader) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/continuity-plans/{plan}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["execution_mode"], "option_e", "{reader}");
    // The saved display mode stays the Plan's own intent; execution is List's.
    assert_eq!(reader["ordering_mode"], "strict_sequential", "{reader}");
    assert_eq!(
        issue_ids(&reader),
        vec![
            authority[0] as i64,
            authority[1] as i64,
            crossover[0] as i64
        ],
        "{reader}"
    );
    assert!(
        !issue_ids(&reader).contains(&(plan_only[0] as i64)),
        "Plan-only issue must not be copied into authoritative intent: {reader}"
    );
    for issue in reader["lanes"][0]["issues"].as_array().unwrap() {
        assert_eq!(
            issue["source_paths"],
            json!([format!("custom-cbl:{list}")]),
            "{issue}"
        );
    }
    let source = &reader["sources"][0];
    assert_eq!(source["revision_sha"], "4255-revision", "{source}");
    assert_eq!(source["content_hash"], "4255-content-hash", "{source}");
    assert_eq!(source["source_path"], "DC/JSA/JSA.cbl", "{source}");
    assert!(source["adopted_at"].is_string(), "{source}");

    // Historical Plan membership is retained as evidence, not as authority.
    let conn = state.pool.get().await.unwrap();
    let retained: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM reading_plan_issues
             WHERE plan_id=$1 AND issue_id=$2",
            &[&plan, &plan_only[0]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(retained, 1, "JSA #26360 provenance must not be deleted");
}

/// Canonical membership order, strict mode, frontier and blockers come from
/// one Option E evaluation shared by the List reader and Plan reader.
#[tokio::test]
async fn list_and_plan_readers_share_membership_order_frontier_and_blockers() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "cpi-frontier").await;
    let (_, first) = seed_series(&state, owner, "JSA", 1, &["1", "2"]).await;
    let (_, crossover) = seed_series(&state, owner, "Crossover", 2, &["1"]).await;
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE issues SET status='read', read_at=NOW() WHERE id=$1",
        &[&first[0]],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO dependencies
           (id, created_at, source_issue_id, target_issue_id, origin, classification, provenance)
         VALUES (4255101, NOW(), $1, $2, 'reader', 'A', 'issue-4255 fixture')",
        &[&first[1], &crossover[0]],
    )
    .await
    .unwrap();
    drop(conn);

    let list = seed_list(
        &state,
        owner,
        "Strict Frontier",
        "strict",
        &[
            (first[0], "none"),
            (first[1], "none"),
            (crossover[0], "hold"),
        ],
    )
    .await;
    let plan = create_plan(
        &state,
        &token,
        &csrf,
        "Frontier Plan",
        "informational",
        plan_nodes(&[crossover[0], first[0], first[1]]),
    )
    .await;
    link_plan(&state, plan, Some(list), None, false).await;

    let (status, list_reader) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/{list}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list_reader}");
    assert_eq!(list_reader["mode"], "strict", "{list_reader}");
    assert_eq!(list_reader["execution_mode"], "option_e", "{list_reader}");
    assert_eq!(
        list_entry_ids(&list_reader),
        vec![first[0] as i64, first[1] as i64, crossover[0] as i64],
        "saved List positions are the canonical order: {list_reader}"
    );
    let entries = list_reader["entries"].as_array().unwrap();
    assert_eq!(entries[0]["availability"], "read", "{entries:?}");
    assert_eq!(entries[1]["availability"], "available", "{entries:?}");
    assert_eq!(entries[2]["availability"], "blocked", "{entries:?}");
    let explanation = &entries[2]["explanation"];
    assert_eq!(explanation["is_blocked"], true, "{explanation}");
    assert!(
        explanation["blocking_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason.as_str().unwrap_or_default().contains("Hold")),
        "hold gate must be named: {explanation}"
    );
    assert!(
        explanation["blocking_dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|dep| dep["issue_id"] == first[1]),
        "crossover blocker must name the unread prerequisite: {explanation}"
    );

    let (status, plan_reader) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/continuity-plans/{plan}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{plan_reader}");
    assert_eq!(plan_reader["execution_mode"], "option_e", "{plan_reader}");
    assert_eq!(
        issue_ids(&plan_reader),
        list_entry_ids(&list_reader),
        "Plan must delegate order to the List, not its saved nodes: {plan_reader}"
    );
    let plan_entries = plan_reader["lanes"][0]["issues"].as_array().unwrap();
    for (plan_issue, list_entry) in plan_entries.iter().zip(entries.iter()) {
        assert_eq!(
            plan_issue["availability"], list_entry["availability"],
            "Plan/List availability must share one evaluation: {plan_issue} {list_entry}"
        );
    }
    assert_eq!(
        plan_reader["blocked_next"].as_array().unwrap().len(),
        1,
        "{plan_reader}"
    );
    assert_eq!(
        plan_reader["blocked_next"][0]["blockers"][0]["issue_id"], first[1],
        "{plan_reader}"
    );
}

/// Strict and loose are distinct saved List intents: the same two cross-series
/// issues produce a strict-order blocker only for the strict List.
#[tokio::test]
async fn strict_and_loose_lists_project_different_blockers_for_the_same_membership() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "cpi-modes").await;
    let (_, first) = seed_series(&state, owner, "Series One", 1, &["1"]).await;
    let (_, second) = seed_series(&state, owner, "Series Two", 2, &["1"]).await;
    let entries = [(first[0], "none"), (second[0], "none")];
    let strict = seed_list(&state, owner, "Strict", "strict", &entries).await;
    let loose = seed_list(&state, owner, "Loose", "loose", &entries).await;

    let (status, strict_reader) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/{strict}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{strict_reader}");
    assert_eq!(strict_reader["mode"], "strict", "{strict_reader}");
    let strict_entries = strict_reader["entries"].as_array().unwrap();
    assert_eq!(
        strict_entries[0]["availability"], "available",
        "{strict_entries:?}"
    );
    assert_eq!(
        strict_entries[1]["availability"], "blocked",
        "{strict_entries:?}"
    );
    assert!(
        strict_entries[1]["explanation"]["blocking_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason.as_str().unwrap_or_default().contains("Strict order")),
        "{strict_entries:?}"
    );

    // Eligibility is one owner-wide graph, so retire the strict List before
    // observing the loose List; otherwise its strict-order edge still applies.
    let conn = state.pool.get().await.unwrap();
    conn.execute("DELETE FROM custom_cbl_lists WHERE id=$1", &[&strict])
        .await
        .unwrap();
    drop(conn);

    let (status, loose_reader) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/{loose}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{loose_reader}");
    assert_eq!(loose_reader["mode"], "loose", "{loose_reader}");
    let loose_entries = loose_reader["entries"].as_array().unwrap();
    assert_eq!(
        loose_entries[0]["availability"], "available",
        "{loose_entries:?}"
    );
    assert_eq!(
        loose_entries[1]["availability"], "available",
        "{loose_entries:?}"
    );
    assert_eq!(
        loose_entries[1]["explanation"]["blocking_dependencies"],
        json!([]),
        "{loose_entries:?}"
    );
}

/// Authoritative reads are read-only: collection, progress, ratings, history,
/// source links and subscription state must be byte-for-byte unchanged.
#[tokio::test]
async fn canonical_reads_preserve_collection_progress_ratings_history_and_subscriptions() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "cpi-preservation").await;
    let (thread, issues) = seed_series(&state, owner, "JSA", 1, &["1", "2"]).await;
    let list = seed_list(
        &state,
        owner,
        "JSA",
        "loose",
        &[(issues[0], "none"), (issues[1], "hold")],
    )
    .await;
    let plan = create_plan(
        &state,
        &token,
        &csrf,
        "JSA Plan",
        "informational",
        plan_nodes(&issues),
    )
    .await;
    link_plan(&state, plan, Some(list), None, true).await;

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
           VALUES (425511, 'JoshCLWren/CBL-ReadingLists', '4255-revision', NOW(), NOW(), NOW());
         INSERT INTO cbl_source_lists
           (id, source_id, source_path, name, declared_issue_count, content_hash,
            revision_sha, active, created_at, updated_at)
           VALUES (425512, 425511, 'DC/JSA/JSA.cbl', 'JSA', 2, '4255-content-hash',
                   '4255-revision', TRUE, NOW(), NOW());
         INSERT INTO external_identities
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
           VALUES (425513, 'comicvine', 'series', '4255-volume', '{}'::json, NOW(), NOW());",
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_source_links
           (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
            source_content_hash, created_at, updated_at)
         VALUES ($1, 425512, $2, '4255-revision', '4255-content-hash', NOW(), NOW())",
        &[&owner, &list],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO thread_external_series_mappings
           (thread_id, external_identity_id, status, created_at, updated_at)
         VALUES ($1, 425513, 'confirmed', NOW(), NOW())",
        &[&thread],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reading_plan_release_sources
           (plan_id, thread_id, external_identity_id, enabled, last_synced_at,
            custom_cbl_list_id, created_at, updated_at)
         VALUES ($1, $2, 425513, FALSE, '2026-11-27T00:00:00Z', $3, NOW(), NOW())",
        &[&plan, &thread, &list],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO collection_exclusions (id, user_id, provider, external_volume_id, created_at)
         VALUES (425514, $1, 'comicvine', 'excluded-volume', NOW())",
        &[&owner],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (id, type, user_id, issue_id, rating, issues_read, timestamp)
         VALUES (425515, 'rate', $1, $2, 4, 1, NOW())",
        &[&owner, &issues[0]],
    )
    .await
    .unwrap();
    conn.execute(
        "UPDATE issues SET status='read', read_at=NOW() WHERE id=$1",
        &[&issues[0]],
    )
    .await
    .unwrap();
    drop(conn);

    async fn snapshot(state: &Arc<AppState>, owner: i32, plan: i32) -> Value {
        let conn = state.pool.get().await.unwrap();
        let issues = conn
            .query(
                "SELECT i.id, i.status, i.read_at::text, i.position FROM issues i
                 JOIN threads t ON t.id=i.thread_id WHERE t.user_id=$1 ORDER BY i.id",
                &[&owner],
            )
            .await
            .unwrap()
            .iter()
            .map(|row| {
                json!([
                    row.get::<_, i32>(0),
                    row.get::<_, String>(1),
                    row.get::<_, Option<String>>(2),
                    row.get::<_, i32>(3)
                ])
            })
            .collect::<Vec<_>>();
        let events = conn
            .query(
                "SELECT id, type, user_id, issue_id, rating, issues_read
                 FROM events WHERE user_id=$1 ORDER BY id",
                &[&owner],
            )
            .await
            .unwrap()
            .iter()
            .map(|row| {
                json!([
                    row.get::<_, i32>(0),
                    row.get::<_, String>(1),
                    row.get::<_, i32>(2),
                    row.get::<_, i32>(3),
                    row.get::<_, Option<f64>>(4),
                    row.get::<_, Option<i32>>(5)
                ])
            })
            .collect::<Vec<_>>();
        let exclusions = conn
            .query(
                "SELECT id, user_id, provider, external_volume_id FROM collection_exclusions
                 WHERE user_id=$1 ORDER BY id",
                &[&owner],
            )
            .await
            .unwrap()
            .iter()
            .map(|row| {
                json!([
                    row.get::<_, i32>(0),
                    row.get::<_, i32>(1),
                    row.get::<_, String>(2),
                    row.get::<_, String>(3)
                ])
            })
            .collect::<Vec<_>>();
        let plan_issues = conn
            .query(
                "SELECT occurrence_id, issue_id, lane_id, display_position, is_checkpoint
                 FROM reading_plan_issues WHERE plan_id=$1 ORDER BY occurrence_id",
                &[&plan],
            )
            .await
            .unwrap()
            .iter()
            .map(|row| {
                json!([
                    row.get::<_, String>(0),
                    row.get::<_, i32>(1),
                    row.get::<_, String>(2),
                    row.get::<_, i32>(3),
                    row.get::<_, bool>(4)
                ])
            })
            .collect::<Vec<_>>();
        let source_links = conn
            .query(
                "SELECT user_id, cbl_source_list_id, custom_cbl_list_id,
                        source_revision_sha, source_content_hash, list_version
                 FROM custom_cbl_source_links ORDER BY id",
                &[],
            )
            .await
            .unwrap()
            .iter()
            .map(|row| {
                json!([
                    row.get::<_, i32>(0),
                    row.get::<_, i32>(1),
                    row.get::<_, i32>(2),
                    row.get::<_, String>(3),
                    row.get::<_, String>(4),
                    row.get::<_, i32>(5)
                ])
            })
            .collect::<Vec<_>>();
        let subscription = conn
            .query(
                "SELECT enabled, last_synced_at::text, custom_cbl_list_id
                 FROM reading_plan_release_sources WHERE plan_id=$1 ORDER BY id",
                &[&plan],
            )
            .await
            .unwrap()
            .iter()
            .map(|row| {
                json!([
                    row.get::<_, bool>(0),
                    row.get::<_, Option<String>>(1),
                    row.get::<_, Option<i32>>(2)
                ])
            })
            .collect::<Vec<_>>();
        json!({
            "issues": issues,
            "events": events,
            "exclusions": exclusions,
            "plan_issues": plan_issues,
            "source_links": source_links,
            "subscription": subscription,
        })
    }

    let before = snapshot(&state, owner, plan).await;
    let (status, plan_reader) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/continuity-plans/{plan}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{plan_reader}");
    assert_eq!(
        plan_reader["release_sources"][0]["enabled"], false,
        "{plan_reader}"
    );
    assert!(
        plan_reader["release_sources"][0]["last_synced_at"]
            .as_str()
            .unwrap()
            .contains("2026-11-27"),
        "{plan_reader}"
    );
    let (status, list_reader) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/{list}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list_reader}");
    assert_eq!(
        snapshot(&state, owner, plan).await,
        before,
        "reader projections must never mutate reader-owned data"
    );

    // Retired Plan storage must not take canonical source links with it. The
    // release subscription is Plan-scoped in current storage (#3679 owns its
    // migration); its state above is preserved through explicit relinking.
    let (status, deleted) = authed(
        &state,
        "DELETE",
        &format!("/api/v2/continuity-plans/{plan}"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted}");
    let (status, after_delete) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/{list}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{after_delete}");
    assert_eq!(
        list_entry_ids(&after_delete),
        vec![issues[0] as i64, issues[1] as i64]
    );
    let conn = state.pool.get().await.unwrap();
    let links: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_source_links
             WHERE custom_cbl_list_id=$1 AND source_revision_sha='4255-revision'
               AND source_content_hash='4255-content-hash'",
            &[&list],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(links, 1, "CBL source provenance is independent of Plans");
    let events: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM events WHERE id=425515 AND rating=4",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(events, 1, "rating history survives Plan retirement");
}
