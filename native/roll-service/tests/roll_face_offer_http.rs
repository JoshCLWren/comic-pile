#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6791: authoritative face plan and replay-safe Roll Again over HTTP.
//!
//! Exercises the mounted v2 router against the canonical disposable
//! PostgreSQL schema. The pure draw's forced Roll Again/bounded tail lives in
//! `roll_offer::face_tests`; these tests prove the transport, alignment,
//! replay and write-count behavior around it.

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

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);
static NEXT_KEY: AtomicUsize = AtomicUsize::new(1);

struct Reader {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn reader_with_series(count: i32) -> Reader {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-face-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("faces-{}", std::process::id());
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!(
                        "2001:db8::{:x}",
                        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
                    ),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": "correct-horse-battery"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .expect("csrf cookie")
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_owned();
    let client = state.pool.get().await.unwrap();
    let user_id: i32 = client
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    for position in 1..=count {
        let thread_id: i32 = client
            .query_one(
                "INSERT INTO threads
                    (user_id, title, issues_remaining, queue_position,
                     total_issues, reading_progress, status, is_blocked)
                 VALUES ($1, $2, 3, $3, 3, '0%', 'active', false)
                 RETURNING id",
                &[&user_id, &format!("Series {position}"), &position],
            )
            .await
            .unwrap()
            .get(0);
        let issue_id: i32 = client
            .query_one(
                "INSERT INTO issues (thread_id, position, status, issue_number, created_at)
                 VALUES ($1, 1, 'unread', '1', NOW()) RETURNING id",
                &[&thread_id],
            )
            .await
            .unwrap()
            .get(0);
        client
            .execute(
                "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2",
                &[&issue_id, &thread_id],
            )
            .await
            .unwrap();
    }
    drop(client);
    Reader {
        state,
        token,
        csrf,
        _guard: guard,
    }
}

fn key(prefix: &str) -> String {
    let serial = NEXT_KEY.fetch_add(1, Ordering::Relaxed) as u128;
    format!(
        "{prefix}{:032x}",
        ((std::process::id() as u128) << 64) | serial
    )
}

impl Reader {
    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        snoozes: &[i32],
    ) -> (StatusCode, Value) {
        let mut cookie = format!("csrf_token={}", self.csrf);
        if !snoozes.is_empty() {
            let ids: Vec<String> = snoozes.iter().map(i32::to_string).collect();
            cookie.push_str(&format!(
                "; comicpile_roll_snoozes=%5B{}%5D",
                ids.join("%2C")
            ));
        }
        let builder = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header("x-csrf-token", &self.csrf)
            .header(header::COOKIE, cookie);
        let request = match body {
            Some(body) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let response = router(self.state.clone()).oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn eligible(&self, snoozes: &[i32]) -> Value {
        let ids: Vec<String> = snoozes.iter().map(i32::to_string).collect();
        let (status, body) = self
            .send(
                "GET",
                &format!("/api/v2/roll/eligible-issue-ids?snoozed={}", ids.join(",")),
                None,
                &[],
            )
            .await;
        assert_eq!(status, StatusCode::OK, "eligible: {body}");
        body
    }

    async fn offer(&self, snoozes: &[i32]) -> Value {
        let (status, body) = self.offer_with_key(snoozes, &key("roll-offer-")).await;
        assert_eq!(status, StatusCode::OK, "offer: {body}");
        body
    }

    async fn offer_with_key(&self, snoozes: &[i32], idempotency_key: &str) -> (StatusCode, Value) {
        self.send(
            "POST",
            "/api/v2/roll/offer",
            Some(json!({
                "timezone": "America/Chicago",
                "snoozed_thread_ids": snoozes,
                "idempotency_key": idempotency_key,
            })),
            snoozes,
        )
        .await
    }

    async fn manual(&self, die: i32) {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/dice-command",
                Some(json!({
                    "kind": "manual_select",
                    "die": die,
                    "idempotency_key": key("roll-")
                })),
                &[],
            )
            .await;
        assert!(status.is_success(), "manual {die}: {status} {body}");
    }

    async fn reset_dice(&self) {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/reset",
                Some(json!({"idempotency_key": key("roll-")})),
                &[],
            )
            .await;
        assert!(status.is_success(), "reset: {status} {body}");
    }

    async fn die(&self) -> i64 {
        let (status, body) = self.send("GET", "/api/v2/roll/die-state", None, &[]).await;
        assert_eq!(status, StatusCode::OK, "die-state: {body}");
        body["die"].as_i64().unwrap()
    }

    async fn event_count(&self, kind: &str) -> i64 {
        self.state
            .pool
            .get()
            .await
            .unwrap()
            .query_one("SELECT count(*) FROM events WHERE type = $1", &[&kind])
            .await
            .unwrap()
            .get(0)
    }

    async fn pending(&self) -> Option<i32> {
        self.state
            .pool
            .get()
            .await
            .unwrap()
            .query_opt(
                "WITH newest AS (SELECT id, thread_id, issue_id FROM (SELECT id, selected_thread_id AS thread_id, issue_id FROM events WHERE user_id = (SELECT id FROM users ORDER BY id LIMIT 1) AND type = 'roll' AND selected_thread_id IS NOT NULL UNION ALL SELECT id, thread_id, NULL::int FROM events WHERE user_id = (SELECT id FROM users ORDER BY id LIMIT 1) AND type = 'unsnooze' AND thread_id IS NOT NULL) s ORDER BY id DESC LIMIT 1) SELECT thread_id FROM newest n WHERE NOT EXISTS (SELECT 1 FROM events c WHERE c.user_id = (SELECT id FROM users ORDER BY id LIMIT 1) AND c.id > n.id AND (c.type = 'reset_dice' OR (c.context->>'source' = 'roll_offer' AND (c.issue_id = n.issue_id OR (n.issue_id IS NULL AND c.thread_id = n.thread_id)))))",
                &[],
            )
            .await
            .unwrap()
            .and_then(|row| row.get::<_, Option<i32>>(0))
    }
}

fn ints(body: &Value, field: &str) -> Vec<i32> {
    body[field]
        .as_array()
        .unwrap_or_else(|| panic!("{field} array in {body}"))
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect()
}

fn assert_offer_matches_plan(offer: &Value, plan: &Value) {
    let faces = plan["faces"].as_array().expect("faces array");
    let direct = offer["direct_face"].as_u64().unwrap() as usize;
    let resolving = offer["resolving_face"].as_u64().unwrap() as usize;
    let landings: Vec<usize> = offer["face_landings"]
        .as_array()
        .expect("landings array")
        .iter()
        .map(|value| value.as_u64().unwrap() as usize)
        .collect();
    assert_eq!(offer["result"], direct as i64);
    assert!(!landings.is_empty());
    assert!(landings.len() <= 3);
    assert!(landings.iter().all(|face| (1..=faces.len()).contains(face)));
    assert!((1..=faces.len()).contains(&resolving));
    let final_face = &faces[direct - 1];
    assert_eq!(final_face["thread_id"], offer["thread_id"]);
    assert_eq!(final_face["issue_id"], offer["issue_id"]);
    assert_ne!(final_face["kind"], "roll_again");
    if landings.len() < 3 {
        assert_eq!(landings.last().copied(), Some(resolving));
    }
    assert!(plan["resolving_faces"]
        .as_array()
        .unwrap()
        .contains(&json!(resolving)));
}

#[tokio::test]
async fn read_and_offer_align_across_d20_sixteen_ten_full_and_zero_one() {
    let reader = reader_with_series(16).await;
    reader.manual(20).await;

    // d20 with sixteen comics: 1-16 direct, 17 Deep Cut (#6790), 18-20 Roll Again.
    let eligible = reader.eligible(&[]).await;
    assert_eq!(eligible["die"], 20);
    let plan = &eligible["face_plan"];
    assert_eq!(plan["comic_count"], 16);
    assert_eq!(plan["requires_roll"], true);
    let faces = plan["faces"].as_array().unwrap();
    assert_eq!(faces.len(), 20);
    for (index, face) in faces[..16].iter().enumerate() {
        assert_eq!(face["kind"], "comic");
        assert_eq!(face["number"], index + 1);
        assert_eq!(face["thread_id"], eligible["thread_ids"][index]);
        assert_eq!(face["issue_id"], eligible["issue_ids"][index]);
    }
    assert_eq!(faces[16]["kind"], "deep_cut");
    let thread_ids = eligible["thread_ids"].as_array().unwrap();
    assert!(thread_ids.contains(&faces[16]["thread_id"]));
    for face in &faces[17..] {
        assert_eq!(face["kind"], "roll_again");
        assert!(face.get("thread_id").is_none());
    }
    let offer = reader.offer(&[]).await;
    assert_offer_matches_plan(&offer, plan);

    // d20 with ten comics after six browser snoozes: one Deep Cut, nine Roll Again.
    reader.reset_dice().await;
    reader.manual(20).await;
    let snoozed = ints(&eligible, "thread_ids")[10..].to_vec();
    let ten = reader.eligible(&snoozed).await;
    assert_eq!(ten["die"], 20);
    assert_eq!(ten["face_plan"]["comic_count"], 10);
    assert_eq!(ten["face_plan"]["faces"].as_array().unwrap().len(), 20);
    let ten_faces = ten["face_plan"]["faces"].as_array().unwrap();
    let rerolls = ten_faces.iter().filter(|face| face["kind"] == "roll_again");
    assert_eq!(rerolls.count(), 9);
    assert_eq!(ten_faces[10]["kind"], "deep_cut");
    let offer = reader.offer(&snoozed).await;
    assert_offer_matches_plan(&offer, &ten["face_plan"]);

    // d10 with ten comics is full: no vacancies, no Roll Again.
    reader.reset_dice().await;
    reader.manual(10).await;
    let full = reader.eligible(&[]).await;
    assert_eq!(full["die"], 10);
    assert_eq!(full["face_plan"]["comic_count"], 10);
    assert_eq!(full["face_plan"]["faces"].as_array().unwrap().len(), 10);
    assert!(full["face_plan"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .all(|face| face["kind"] == "comic"));
    let offer = reader.offer(&[]).await;
    assert_offer_matches_plan(&offer, &full["face_plan"]);

    // Every supported ladder exposes the same ordered plan through the read.
    for die in [2, 4, 6, 8, 10, 12, 20] {
        reader.reset_dice().await;
        reader.manual(die).await;
        let ladder = reader.eligible(&[]).await;
        assert_eq!(ladder["die"], die);
        assert_eq!(ladder["face_plan"]["die"], die);
        let faces = ladder["face_plan"]["faces"].as_array().unwrap();
        assert!(faces.len() <= die as usize);
        assert_eq!(
            faces.iter().filter(|face| face["kind"] == "comic").count(),
            ladder["face_plan"]["comic_count"].as_u64().unwrap() as usize
        );
        assert_eq!(
            faces
                .iter()
                .map(|face| face["number"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            (1..=faces.len() as u64).collect::<Vec<_>>()
        );
        let offer = reader.offer(&[]).await;
        assert_offer_matches_plan(&offer, &ladder["face_plan"]);
    }

    // One comic is Read Now: one face, no physical roll.
    reader.reset_dice().await;
    reader.manual(20).await;
    let all_threads = ints(&full, "thread_ids")
        .into_iter()
        .chain(snoozed.iter().copied())
        .collect::<Vec<_>>();
    assert_eq!(all_threads.len(), 16);
    let one = reader.eligible(&all_threads[1..]).await;
    assert_eq!(one["face_plan"]["comic_count"], 1);
    assert_eq!(one["face_plan"]["requires_roll"], false);
    assert_eq!(one["face_plan"]["faces"].as_array().unwrap().len(), 1);
    let one_key = key("roll-one-");
    let (status, offer) = reader.offer_with_key(&all_threads[1..], &one_key).await;
    assert_eq!(status, StatusCode::OK, "one-comic offer: {offer}");
    assert!(offer["face_landings"].as_array().unwrap().is_empty());
    assert_eq!(offer["direct_face"], 1);
    assert_eq!(offer["resolving_face"], 1);
    // Same-key replay of the empty-landings shape is exact, not `[1]`.
    let (status, replay) = reader.offer_with_key(&all_threads[1..], &one_key).await;
    assert_eq!(status, StatusCode::OK, "one-comic replay: {replay}");
    assert_eq!(replay["face_landings"], offer["face_landings"]);
    assert!(replay["face_landings"].as_array().unwrap().is_empty());
    assert_eq!(replay["direct_face"], offer["direct_face"]);
    assert_eq!(replay["resolving_face"], offer["resolving_face"]);
    assert_eq!(replay["thread_id"], offer["thread_id"]);

    // Every eligible thread snoozed leaves no offer.
    reader.reset_dice().await;
    reader.manual(20).await;
    let exhausted = reader.eligible(&all_threads).await;
    assert!(ints(&exhausted, "thread_ids").is_empty());
    assert!(exhausted["face_plan"]["faces"]
        .as_array()
        .unwrap()
        .is_empty());
    let (status, _) = reader
        .offer_with_key(&all_threads, &key("roll-offer-"))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn same_key_replay_returns_the_stored_sequence_without_another_event() {
    let reader = reader_with_series(16).await;
    reader.manual(20).await;
    let idempotency_key = key("roll-replay-");
    let die = reader.die().await;

    let (status, first) = reader.offer_with_key(&[], &idempotency_key).await;
    assert_eq!(status, StatusCode::OK, "first: {first}");
    assert_eq!(reader.event_count("roll").await, 1);
    assert_eq!(reader.event_count("snooze").await, 0);
    assert_eq!(reader.die().await, die);
    assert_eq!(
        reader.pending().await,
        Some(first["thread_id"].as_i64().unwrap() as i32)
    );

    let (status, second) = reader.offer_with_key(&[], &idempotency_key).await;
    assert_eq!(status, StatusCode::OK, "replay: {second}");
    for field in [
        "thread_id",
        "issue_id",
        "issue_number",
        "die_size",
        "result",
        "face_landings",
        "resolving_face",
        "direct_face",
        "snoozed_thread_id",
    ] {
        assert_eq!(first[field], second[field], "{field} must replay exactly");
    }
    assert_eq!(reader.event_count("roll").await, 1, "no second roll event");
    assert_eq!(reader.event_count("snooze").await, 0, "no second snooze");
    assert_eq!(reader.die().await, die, "replay never steps the die");
}

#[tokio::test]
async fn automatic_roll_again_never_snoozes_or_steps_the_die() {
    let reader = reader_with_series(2).await;
    reader.manual(20).await;
    let mut saw_roll_again = false;
    for _ in 0..10 {
        let die = reader.die().await;
        let rolls = reader.event_count("roll").await;
        let snoozes = reader.event_count("snooze").await;
        let pending = reader.pending().await;
        let offer = reader.offer(&[]).await;
        let landings = offer["face_landings"].as_array().unwrap();
        saw_roll_again |= landings.len() > 1;
        assert!(landings.len() <= 3);
        assert_eq!(reader.event_count("roll").await, rolls + 1);
        // A first offer with no pending selection never snoozes or steps.
        if pending.is_none() {
            assert_eq!(reader.event_count("snooze").await, snoozes);
            assert_eq!(reader.die().await, die);
        }
        reader.reset_dice().await;
        reader.manual(20).await;
    }
    // d20 with two comics has 18 Roll Again faces; ten attempts without one
    // would be a broken plan, but the invariant assertions above do not
    // depend on this branch being taken.
    assert!(
        saw_roll_again,
        "the plan must expose Roll Again when it has vacancies"
    );
}
