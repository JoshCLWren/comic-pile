#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8338: a direct read rating updates the die, the die-bounded eligible pool
//! and reading-order eligibility exactly like a Roll rating, without
//! repositioning the queue or retiring a pending offer, and undo consistently
//! reverses all of it. Exercised through the mounted router against the
//! canonical disposable PostgreSQL schema.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

#[path = "direct_rating_dice_8338_http/support.rs"]
mod support;

use support::{authed, send, Fixture};

/// The acceptance contract: a manual Read Now save is a real rating. The die
/// steps through the same liked-threshold rule as a Roll completion, the
/// response carries the committed projection, the eligible pool version moves,
/// and the queue keeps the reader's placement (#8338).
#[tokio::test]
async fn manual_direct_read_steps_the_die_without_repositioning_the_queue() {
    let fixture = Fixture::new("direct-dice-8338", 2).await;
    let (first_thread, second_thread) = (fixture.threads[0], fixture.threads[1]);
    let rated_issue = fixture.issues[1][0];

    assert_eq!(fixture.die().await, 6, "the reader starts at the d6 default");
    let pool_before = fixture.pool().await;
    assert_eq!(
        Fixture::pool_threads(&pool_before),
        vec![first_thread, second_thread],
        "both unread frontiers start eligible"
    );

    let (status, response) = fixture
        .patch(
            rated_issue,
            json!({
                "status": "read",
                "rating": 4.5,
                "source": "direct",
                "idempotency_key": "direct-dice-8338-rate-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    // 4.5 is at or above the default liked threshold: the die steps down.
    assert_eq!(response["die_after"], json!(4));
    assert_eq!(response["die_state"]["die"], json!(4));
    assert!(
        response["pool_version"].as_i64().unwrap() > pool_before["pool_version"].as_i64().unwrap(),
        "the committed write moved the pool version"
    );

    // The queue keeps the reader's placement: a liked Roll completion would
    // have promoted this series to the front, a direct save never repositions.
    assert_eq!(fixture.thread_state(second_thread).await.3, 2);
    assert_eq!(fixture.thread_state(first_thread).await.3, 1);

    // The committed projection equals fresh reads: no reload or roll needed.
    assert_eq!(fixture.die().await, 4);
    let pool_after = fixture.pool().await;
    assert_eq!(pool_after["pool_version"], response["pool_version"]);
    assert_eq!(pool_after["die"], json!(4));
    assert_eq!(
        Fixture::pool_threads(&pool_after),
        vec![first_thread, second_thread],
        "the series stays eligible through its advanced frontier"
    );
    let (thread_status, remaining, next_unread, _, _) = fixture.thread_state(second_thread).await;
    assert_eq!(thread_status, "active");
    assert_eq!(remaining, 1);
    assert_eq!(next_unread, Some(fixture.issues[1][1]));
    let (issue_status, read_at) = fixture.issue_status(rated_issue).await;
    assert_eq!(issue_status, "read");
    assert!(read_at.is_some(), "the read is recorded");
}

/// Consistent read/rating semantics: the same rating steps the die identically
/// whether the read started from Roll or from a manual Read Now (#8338).
#[tokio::test]
async fn roll_offer_rating_applies_the_identical_die_rule() {
    let fixture = Fixture::new("roll-dice-8338", 2).await;
    let rated_issue = fixture.issues[0][0];

    let (status, response) = fixture
        .patch(
            rated_issue,
            json!({
                "status": "read",
                "rating": 4.5,
                "source": "roll_offer",
                "idempotency_key": "roll-dice-8338-rate-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    // The same rating that stepped a direct save d6 -> d4 steps this one the
    // same way, from any source.
    assert_eq!(response["die_after"], json!(4));
    assert_eq!(response["die_state"]["die"], json!(4));
    assert_eq!(fixture.die().await, 4);
}

/// A direct read of the last unread issue completes the series and removes it
/// from the eligible pool, exactly like the Roll completion (#8338).
#[tokio::test]
async fn direct_read_of_the_last_issue_completes_the_series_and_leaves_the_pool() {
    let fixture = Fixture::new("complete-8338", 1).await;
    let thread_id = fixture.threads[0];
    let rated_issue = fixture.issues[0][0];
    let pool_before = fixture.pool().await;
    assert!(Fixture::pool_threads(&pool_before).contains(&thread_id));

    let (status, response) = fixture
        .patch(
            rated_issue,
            json!({
                "status": "read",
                "rating": 4.5,
                "source": "direct",
                "idempotency_key": "complete-8338-rate-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["die_after"], json!(4));
    assert_eq!(response["thread"]["status"], json!("completed"));
    assert_eq!(response["thread"]["issues_remaining"], json!(0));

    let (thread_status, remaining, _, _, _) = fixture.thread_state(thread_id).await;
    assert_eq!(thread_status, "completed");
    assert_eq!(remaining, 0);

    let pool_after = fixture.pool().await;
    assert!(
        pool_after["pool_version"].as_i64().unwrap() > pool_before["pool_version"].as_i64().unwrap(),
        "the completion moved the pool version"
    );
    assert!(
        !Fixture::pool_threads(&pool_after).contains(&thread_id),
        "a completed series leaves the eligible pool"
    );
}

/// Reading-order eligibility: a direct read of a prerequisite releases the
/// dependent series into the eligible pool, and marking the prerequisite
/// unread re-blocks it. The die does not move for the rating-less correction.
#[tokio::test]
async fn direct_read_of_a_prerequisite_unlocks_the_dependent_series() {
    let fixture = Fixture::new("unlock-8338", 2).await;
    let (prerequisite_thread, dependent_thread) = (fixture.threads[0], fixture.threads[1]);
    let prerequisite_issue = fixture.issues[0][0];
    let dependent_issue = fixture.issues[1][0];
    fixture.add_prerequisite(prerequisite_issue, dependent_issue).await;
    fixture.mark_blocked(dependent_thread).await;

    let pool_before = fixture.pool().await;
    let before = Fixture::pool_threads(&pool_before);
    assert!(
        before.contains(&prerequisite_thread),
        "the prerequisite series is eligible"
    );
    assert!(
        !before.contains(&dependent_thread),
        "the dependent series waits on its unread prerequisite"
    );

    let (status, response) = fixture
        .patch(
            prerequisite_issue,
            json!({
                "status": "read",
                "rating": 4.5,
                "source": "direct",
                "idempotency_key": "unlock-8338-rate-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["die_after"], json!(4));
    assert!(
        !fixture.thread_state(dependent_thread).await.4,
        "reading the prerequisite clears the dependent thread's blocked flag"
    );
    let pool_after = fixture.pool().await;
    let after = Fixture::pool_threads(&pool_after);
    assert!(
        after.contains(&dependent_thread),
        "the newly unlocked series becomes eligible"
    );
    assert!(
        after.contains(&prerequisite_thread),
        "the prerequisite series keeps its advanced frontier"
    );

    // A rating-less unread is a status correction, not a rating: the die stays.
    let (status, response) = fixture
        .patch(
            prerequisite_issue,
            json!({
                "status": "unread",
                "source": "direct",
                "idempotency_key": "unlock-8338-unread-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert!(response["die_after"].is_null(), "no rating changed, so no die step");
    assert_eq!(fixture.die().await, 4);
    assert!(
        fixture.thread_state(dependent_thread).await.4,
        "marking the prerequisite unread re-blocks the dependent series"
    );
    let pool_restored = fixture.pool().await;
    assert!(
        !Fixture::pool_threads(&pool_restored).contains(&dependent_thread),
        "the re-blocked series leaves the eligible pool"
    );
}

/// Undo consistently reverses a direct rating: the die returns to the die the
/// reader saw, the issue returns to unread, series progress returns, and the
/// eligible pool recomputes (#8338).
#[tokio::test]
async fn undo_of_a_direct_rating_restores_the_die_read_state_and_eligibility() {
    let fixture = Fixture::new("undo-8338", 2).await;
    let second_thread = fixture.threads[1];
    let rated_issue = fixture.issues[1][0];
    let pool_before = fixture.pool().await;
    let version_before = pool_before["pool_version"].as_i64().unwrap();

    let (status, response) = fixture
        .patch(
            rated_issue,
            json!({
                "status": "read",
                "rating": 4.5,
                "source": "direct",
                "idempotency_key": "undo-8338-rate-0001"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["die_after"], json!(4));
    let snapshot_id = response["undo_snapshot_id"]
        .as_i64()
        .expect("the direct rating leaves an undo point");

    let (undo_status, _) = send(
        &fixture.state,
        authed(
            "POST",
            &format!("/api/v2/undo/snapshots/{snapshot_id}/restore"),
            &fixture.token,
            &fixture.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(undo_status, StatusCode::NO_CONTENT);

    assert_eq!(fixture.die().await, 6, "undo restores the pre-rating die");
    let (issue_status, read_at) = fixture.issue_status(rated_issue).await;
    assert_eq!(issue_status, "unread");
    assert!(read_at.is_none(), "the read is reversed");
    let (thread_status, remaining, next_unread, _, _) = fixture.thread_state(second_thread).await;
    assert_eq!(thread_status, "active");
    assert_eq!(remaining, 2, "series progress is reversed");
    assert_eq!(next_unread, Some(rated_issue));

    let pool_after = fixture.pool().await;
    assert!(
        pool_after["pool_version"].as_i64().unwrap() > version_before,
        "the undo recomputed the pool version"
    );
    assert_eq!(
        Fixture::pool_threads(&pool_after),
        vec![fixture.threads[0], second_thread],
        "the restored frontier is eligible again"
    );
}
