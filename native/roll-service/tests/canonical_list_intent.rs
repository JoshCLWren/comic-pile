#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #4255 closure-critical verification: the canonical Reading List is the sole
//! execution authority for reading order and eligibility.
//!
//! Every test runs the mounted Rust router against a disposable PostgreSQL
//! database loaded from the canonical migrations. The fixtures are synthetic:
//! no production data, external service or compatibility projection is used.
//!
//! Covered contract: strict and loose Lists over the same membership project
//! different availability and blockers from the one canonical graph.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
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

async fn register(state: &Arc<AppState>, label: &str) -> (String, String, i32) {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    comicpile_roll_service::test_support::seeded_user::seed_user(state, &username).await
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
               (title, issues_remaining, queue_position, status, user_id, created_at)
             VALUES ($1,0,$2,'active',$3,NOW()) RETURNING id",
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

/// Ported from the retired Plan-era preservation test (#3678): the canonical
/// List half only. Reading the List reader/detail projections must never
/// mutate progress, ratings history, exclusions, source links, or the
/// list-owned release subscription.
#[tokio::test]
async fn canonical_list_reads_preserve_progress_ratings_history_and_subscriptions() {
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

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
          VALUES (425511, 'JoshCLWren/CBL-ReadingLists', '4255-revision', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
          VALUES (425512, 425511, 'DC/JSA/JSA.cbl', 'JSA', 2, '4255-content-hash',
                  '4255-revision', TRUE, NOW(), NOW());
        INSERT INTO custom_cbl_source_links
          (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
           source_content_hash, created_at, updated_at)
          VALUES ({owner}, 425512, {list}, '4255-revision', '4255-content-hash', NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
          VALUES (425513, 'comicvine', 'series', '4255-volume', '{{}}'::json, NOW(), NOW());
        INSERT INTO reading_plan_release_sources
          (id, plan_id, thread_id, external_identity_id, enabled, last_synced_at,
           custom_cbl_list_id, created_at, updated_at)
          VALUES (4255003, NULL, {thread}, 425513, FALSE, '2026-11-27T00:00:00Z',
                  {list}, NOW(), NOW());
        INSERT INTO collection_exclusions (id, user_id, provider, external_volume_id, created_at)
          VALUES (425514, {owner}, 'comicvine', 'excluded-volume', NOW());
        INSERT INTO events (id, type, user_id, issue_id, rating, issues_read, timestamp)
          VALUES (425515, 'rate', {owner}, {issue0}, 4, 1, NOW());
        "#,
        list = list,
        owner = owner,
        thread = thread,
        issue0 = issues[0]
    ))
    .await
    .unwrap();
    conn.execute(
        "UPDATE issues SET status='read', read_at=NOW() WHERE id=$1",
        &[&issues[0]],
    )
    .await
    .unwrap();
    drop(conn);

    async fn snapshot(state: &Arc<AppState>, owner: i32, list: i32) -> Value {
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
                 FROM reading_plan_release_sources WHERE custom_cbl_list_id=$1 ORDER BY id",
                &[&list],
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
            "source_links": source_links,
            "subscription": subscription,
        })
    }

    let before = snapshot(&state, owner, list).await;
    let (status, list_reader) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/{list}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list_reader}");
    let (status, list_detail) = get(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/{list}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list_detail}");
    assert_eq!(
        snapshot(&state, owner, list).await,
        before,
        "canonical read projections must never mutate reader-owned data"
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
    assert_eq!(links, 1, "CBL source provenance survives canonical reads");
    let events: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM events WHERE id=425515 AND rating=4",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(events, 1, "rating history survives canonical reads");
    let subscription: Option<bool> = conn
        .query_opt(
            "SELECT enabled FROM reading_plan_release_sources
             WHERE custom_cbl_list_id=$1 ORDER BY id LIMIT 1",
            &[&list],
        )
        .await
        .unwrap()
        .map(|row| row.get(0));
    assert_eq!(subscription, Some(false), "subscription state is preserved");
}

/// Regression for #7298: a Thread that has both a strict authored list and an
/// unordered list must expose ONE frontier across Roll, Queue and Thread
/// Detail. The strict list defines the authored order B#1 -> A#3 -> A#1; the
/// unordered list adds A#2 and A#3. An unordered-only issue never leapfrogs an
/// unread strict anchor, and once the anchors are read it is offered instead of
/// staying blocked behind natural series order.
#[tokio::test]
async fn mixed_strict_thread_keeps_one_frontier_across_roll_offer_and_thread_projection() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "cpi-unordered-strict-mix").await;

    // Thread A: issues #1 (id 11), #2 (id 12), #3 (id 13) in natural order.
    // Thread B: issue #1 (id 21).
    let (thread_a, issues_a) = seed_series(&state, owner, "Series A", 1, &["1", "2", "3"]).await;
    let (thread_b, issues_b) = seed_series(&state, owner, "Series B", 2, &["1"]).await;
    let a1 = issues_a[0]; // A#1
    let a2 = issues_a[1]; // A#2 (unordered-only)
    let a3 = issues_a[2]; // A#3 (in both strict and unordered)
    let b1 = issues_b[0]; // B#1

    // Strict list: authored order B#1 -> A#3 -> A#1
    let _strict = seed_list(
        &state,
        owner,
        "Strict",
        "strict",
        &[(b1, "none"), (a3, "none"), (a1, "none")],
    )
    .await;

    // Unordered list: A#2 and A#3 (no positional ordering among members)
    let _unordered = seed_list(
        &state,
        owner,
        "Unordered",
        "unordered",
        &[(a2, "none"), (a3, "none")],
    )
    .await;

    async fn thread_projection(
        state: &Arc<AppState>,
        token: &str,
        csrf: &str,
        thread: i32,
    ) -> Value {
        let (status, detail) = get(state, token, csrf, &format!("/api/v2/threads/{thread}")).await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        detail
    }

    async fn roll_offer(
        state: &Arc<AppState>,
        token: &str,
        csrf: &str,
        snoozed: i32,
        key: &str,
    ) -> (StatusCode, Value) {
        let builder = Request::builder()
            .method("POST")
            .uri("/api/v2/roll/offer?deterministic=true")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .header(header::CONTENT_TYPE, "application/json");
        let body = json!({"idempotency_key": key, "snoozed_thread_ids": [snoozed]});
        let (status, value, _) =
            send(state, builder.body(Body::from(body.to_string())).unwrap()).await;
        (status, value)
    }

    async fn read_issue(state: &Arc<AppState>, issue: i32) {
        let conn = state.pool.get().await.unwrap();
        conn.execute(
            "UPDATE issues SET status='read', read_at=NOW() WHERE id=$1",
            &[&issue],
        )
        .await
        .unwrap();
    }

    // 1. The canonical frontier is A#3, blocked by strict B#1. Thread Detail
    //    says blocked, and Roll (with B snoozed) refuses to bypass it.
    let detail = thread_projection(&state, &token, &csrf, thread_a).await;
    assert_eq!(detail["next_unread_issue_id"].as_i64(), Some(a3 as i64));
    assert_eq!(detail["is_blocked"].as_bool(), Some(true));
    let (status, roll) = roll_offer(&state, &token, &csrf, thread_b, "det-offer-0").await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a strict-blocked frontier must not be bypassed: {roll}"
    );

    // 2. Reading B#1 unlocks A#3; A#2 must not leapfrog it.
    read_issue(&state, b1).await;
    let detail = thread_projection(&state, &token, &csrf, thread_a).await;
    assert_eq!(detail["next_unread_issue_id"].as_i64(), Some(a3 as i64));
    assert_eq!(detail["is_blocked"].as_bool(), Some(false));
    let (status, roll) = roll_offer(&state, &token, &csrf, thread_b, "det-offer-1").await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    assert_eq!(roll["issue_id"].as_i64(), Some(a3 as i64));

    // 3. Reading A#3 moves the strict anchor to A#1.
    read_issue(&state, a3).await;
    let detail = thread_projection(&state, &token, &csrf, thread_a).await;
    assert_eq!(detail["next_unread_issue_id"].as_i64(), Some(a1 as i64));
    assert_eq!(detail["is_blocked"].as_bool(), Some(false));
    let (status, roll) = roll_offer(&state, &token, &csrf, thread_b, "det-offer-2").await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    assert_eq!(roll["issue_id"].as_i64(), Some(a1 as i64));

    // 4. Reading A#1 leaves the unordered-only A#2; it is the frontier and is
    //    offered (unordered membership does not leave it permanently gated).
    read_issue(&state, a1).await;
    let detail = thread_projection(&state, &token, &csrf, thread_a).await;
    assert_eq!(detail["next_unread_issue_id"].as_i64(), Some(a2 as i64));
    assert_eq!(detail["is_blocked"].as_bool(), Some(false));
    let (status, roll) = roll_offer(&state, &token, &csrf, thread_b, "det-offer-3").await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    assert_eq!(roll["issue_id"].as_i64(), Some(a2 as i64));
}
