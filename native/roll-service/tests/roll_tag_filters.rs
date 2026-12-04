#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #5962: persistent reader-owned Roll include/exclude tag constraints through
//! the mounted router and the canonical Reading List eligibility inputs.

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
static NEXT_OFFER_KEY: AtomicUsize = AtomicUsize::new(1);

fn offer_key() -> String {
    format!(
        "roll-offer-{:032x}",
        ((std::process::id() as u128) << 64)
            | NEXT_OFFER_KEY.fetch_add(1, Ordering::Relaxed) as u128
    )
}

struct Reader {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: Option<tokio::sync::MutexGuard<'static, ()>>,
}

impl Reader {
    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let builder = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header("x-csrf-token", &self.csrf)
            .header(header::COOKIE, format!("csrf_token={}", self.csrf));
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

    async fn create_tag(&self, name: &str) -> i32 {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/tags",
                Some(json!({"name": name, "color": "red"})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        body["tag"]["id"].as_i64().unwrap() as i32
    }

    async fn assign(&self, tag_id: i32, target_type: &str, target_id: i32) {
        let (status, body) = self
            .send(
                "POST",
                &format!("/api/v2/tags/{tag_id}/assignments"),
                Some(json!({"target_type": target_type, "target_id": target_id})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
    }

    async fn patch_filters(&self, body: Value) -> (StatusCode, Value) {
        self.send("PATCH", "/api/v2/roll/tagFilters", Some(body))
            .await
    }

    async fn eligible(&self) -> Value {
        let (status, body) = self
            .send("GET", "/api/v2/roll/eligible-issue-ids", None)
            .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        body
    }

    async fn initialize_session(&self) {
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/readingSessions",
                Some(json!({"timezone": "UTC"})),
            )
            .await;
        assert!(status.is_success(), "readingSessions: {status} {body:?}");
    }

    async fn offer(&self) -> Value {
        self.initialize_session().await;
        let (status, body) = self
            .send(
                "POST",
                "/api/v2/roll/offer",
                Some(json!({
                    "timezone": "UTC",
                    "snoozed_thread_ids": [],
                    "idempotency_key": offer_key(),
                })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        body
    }

    async fn die(&self) -> i32 {
        let (status, body) = self.send("GET", "/api/v2/roll/die-state", None).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        body["die"].as_i64().unwrap() as i32
    }
}

/// A reader with `count` active series, one unread issue each, in queue order.
async fn reader_with_series(count: i32) -> (Reader, Vec<(i32, i32)>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-tag-filters-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let (mut reader, series) = add_reader(&state, count).await;
    reader._guard = Some(guard);
    (reader, series)
}

/// Register another owner against an already-reset database, without
/// truncating the first owner's rows.
async fn add_reader(state: &Arc<AppState>, count: i32) -> (Reader, Vec<(i32, i32)>) {
    let username = format!(
        "tag-filter-{}-{}",
        std::process::id(),
        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
    );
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
    let mut series = Vec::new();
    for position in 1..=count {
        let thread_id: i32 = client
            .query_one(
                "INSERT INTO threads
                    (user_id, title, issues_remaining, queue_position,
                     total_issues, reading_progress, status, is_blocked)
                 VALUES ($1, $2, 1, $3, 1, '0%', 'active', false)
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
        series.push((thread_id, issue_id));
    }
    drop(client);
    (
        Reader {
            state: state.clone(),
            token,
            csrf,
            user_id,
            _guard: None,
        },
        series,
    )
}

fn thread_ids(body: &Value) -> Vec<i32> {
    body["thread_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_i64().unwrap() as i32)
        .collect()
}

#[tokio::test]
async fn absent_setting_is_neutral_and_leaves_the_pool_unchanged() {
    let (reader, series) = reader_with_series(3).await;
    let (status, body) = reader.send("GET", "/api/v2/roll/tagFilters", None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], false);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"], json!([]));
    assert_eq!(body["exclude_tags"], json!([]));
    let eligible = reader.eligible().await;
    assert_eq!(
        thread_ids(&eligible),
        series.iter().map(|(thread, _)| *thread).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn any_inclusion_keeps_candidates_with_one_of_the_tags() {
    let (reader, series) = reader_with_series(3).await;
    let first = reader.create_tag("Filter One").await;
    let second = reader.create_tag("Filter Two").await;
    reader.assign(first, "Thread", series[0].0).await;
    reader.assign(second, "Thread", series[1].0).await;

    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [first, second],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], true);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(
        thread_ids(&reader.eligible().await),
        vec![series[0].0, series[1].0]
    );
}

#[tokio::test]
async fn all_inclusion_requires_every_tag_and_reports_all_filtered() {
    let (reader, series) = reader_with_series(3).await;
    let first = reader.create_tag("All One").await;
    let second = reader.create_tag("All Two").await;
    reader.assign(first, "Thread", series[0].0).await;
    reader.assign(second, "Thread", series[0].0).await;
    reader.assign(first, "Thread", series[1].0).await;

    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "all",
            "include_tag_ids": [first, second],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(thread_ids(&reader.eligible().await), vec![series[0].0]);

    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "all",
            "include_tag_ids": [first, second],
            "exclude_tag_ids": [first]
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let eligible = reader.eligible().await;
    assert!(thread_ids(&eligible).is_empty());
    assert_eq!(eligible["pool_reason"], "all_filtered");
}

#[tokio::test]
async fn exclusion_wins_when_both_sides_match() {
    let (reader, series) = reader_with_series(2).await;
    let keep = reader.create_tag("Keep").await;
    let drop = reader.create_tag("Drop").await;
    reader.assign(keep, "Thread", series[0].0).await;
    reader.assign(drop, "Thread", series[0].0).await;
    reader.assign(keep, "Thread", series[1].0).await;

    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [keep],
            "exclude_tag_ids": [drop]
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(thread_ids(&reader.eligible().await), vec![series[1].0]);
}

#[tokio::test]
async fn direct_issue_inheritance_reaches_the_candidate_constraint() {
    let (reader, series) = reader_with_series(2).await;
    let direct = reader.create_tag("Direct Issue").await;
    reader.assign(direct, "Issue", series[0].1).await;
    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [direct],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(thread_ids(&reader.eligible().await), vec![series[0].0]);
}

#[tokio::test]
async fn continuity_plan_inheritance_reaches_plan_members() {
    let (reader, series) = reader_with_series(2).await;
    let tag = reader.create_tag("Plan Tag").await;
    let client = reader.state.pool.get().await.unwrap();
    let plan_id: i32 = client
        .query_one(
            "INSERT INTO continuity_plans
                (user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
             VALUES ($1, 'Plan', 'informational', '{}'::json, '{}'::json, NOW(), NOW())
             RETURNING id",
            &[&reader.user_id],
        )
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "INSERT INTO reading_plan_issues
                (plan_id, occurrence_id, issue_id, lane_id, display_position)
             VALUES ($1, 'occurrence-1', $2, 'main', 1)",
            &[&plan_id, &series[1].1],
        )
        .await
        .unwrap();
    drop(client);
    reader.assign(tag, "ContinuityPlan", plan_id).await;

    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [tag],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(thread_ids(&reader.eligible().await), vec![series[1].0]);
}

#[tokio::test]
async fn filters_are_owner_scoped_and_do_not_leak_across_readers() {
    let (owner, series) = reader_with_series(2).await;
    let tag = owner.create_tag("Owner Only").await;
    owner.assign(tag, "Thread", series[0].0).await;
    assert_eq!(
        owner
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [tag],
                "exclude_tag_ids": []
            }))
            .await
            .0,
        StatusCode::OK
    );

    // A second reader on the same database sees the neutral state and the
    // unfiltered pool, and cannot reference the first reader's private tag.
    let (other, other_series) = add_reader(&owner.state, 2).await;
    assert_ne!(owner.user_id, other.user_id);
    let (status, body) = other.send("GET", "/api/v2/roll/tagFilters", None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], false);
    assert_eq!(
        thread_ids(&other.eligible().await),
        other_series
            .iter()
            .map(|(thread, _)| *thread)
            .collect::<Vec<_>>()
    );
    // The owner's private tag is not visible, so it cannot be referenced.
    let (status, _) = other
        .patch_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [tag],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn invalid_modes_bounds_duplicates_and_unavailable_tags_are_rejected() {
    let (reader, _series) = reader_with_series(1).await;
    let tag = reader.create_tag("Reject").await;
    for body in [
        json!({"include_mode": "some", "include_tag_ids": [tag], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [tag, tag], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [0], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [tag], "exclude_tag_ids": [i32::MAX]}),
        json!({"include_mode": "any", "include_tag_ids": (1..=101).collect::<Vec<i32>>(), "exclude_tag_ids": []}),
    ] {
        let (status, response) = reader.patch_filters(body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{response:?}");
    }
}

#[tokio::test]
async fn filtering_never_changes_the_die_or_manual_issue_access() {
    let (reader, series) = reader_with_series(2).await;
    let tag = reader.create_tag("Exclude Me").await;
    reader.assign(tag, "Thread", series[0].0).await;
    let before = reader.die().await;
    assert_eq!(
        reader
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [],
                "exclude_tag_ids": [tag]
            }))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(reader.die().await, before);
    let eligible = reader.eligible().await;
    assert_eq!(thread_ids(&eligible), vec![series[1].0]);
    // The excluded issue is still directly readable; the constraint only
    // narrows the automatic Roll pool.
    let (status, body) = reader
        .send("GET", &format!("/api/v2/issues/{}", series[0].1), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["id"], series[0].1);
}

#[tokio::test]
async fn a_pending_offer_stays_finishable_after_filters_exclude_it() {
    let (reader, series) = reader_with_series(2).await;
    let offered = reader.offer().await;
    let pending_thread = offered["thread_id"].as_i64().unwrap() as i32;
    assert!(series.iter().any(|(thread, _)| *thread == pending_thread));

    let tag = reader.create_tag("Pending Exclude").await;
    reader.assign(tag, "Thread", pending_thread).await;
    assert_eq!(
        reader
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [],
                "exclude_tag_ids": [tag]
            }))
            .await
            .0,
        StatusCode::OK
    );

    // The filtered pool no longer offers that face, but the already-pending
    // offer keeps the same thread so the reader can finish the read.
    assert!(!thread_ids(&reader.eligible().await).contains(&pending_thread));
    let (status, bootstrap) = reader.send("GET", "/api/v2/roll/bootstrap", None).await;
    assert_eq!(status, StatusCode::OK, "{bootstrap:?}");
    assert_eq!(
        bootstrap["pending_thread_id"].as_i64().unwrap() as i32,
        pending_thread
    );
}

#[tokio::test]
async fn an_offer_with_an_empty_filtered_pool_names_the_filters_truthfully() {
    let (reader, _series) = reader_with_series(2).await;
    let tag = reader.create_tag("Matches Nothing").await;
    assert_eq!(
        reader
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [tag],
                "exclude_tag_ids": []
            }))
            .await
            .0,
        StatusCode::OK
    );
    reader.initialize_session().await;
    let (status, body) = reader
        .send(
            "POST",
            "/api/v2/roll/offer",
            Some(json!({
                "timezone": "UTC",
                "snoozed_thread_ids": [],
                "idempotency_key": offer_key(),
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    assert_eq!(
        body["detail"],
        "No eligible comics match your Roll tag filters. Clear or change the filters in Roll."
    );
}

#[tokio::test]
async fn clearing_the_setting_restores_the_unfiltered_pool() {
    let (reader, series) = reader_with_series(3).await;
    let tag = reader.create_tag("Temporary").await;
    reader.assign(tag, "Thread", series[0].0).await;
    assert_eq!(
        reader
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [],
                "exclude_tag_ids": [tag]
            }))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(thread_ids(&reader.eligible().await).len(), 2);
    assert_eq!(
        reader
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [],
                "exclude_tag_ids": []
            }))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(thread_ids(&reader.eligible().await).len(), 3);
    let (_, body) = reader.send("GET", "/api/v2/roll/tagFilters", None).await;
    assert_eq!(body["active"], false);
    assert_eq!(body["exclude_tags"], json!([]));
}
