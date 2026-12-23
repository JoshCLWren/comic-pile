#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regressions for the pre-drawn roll store (#7507).

use comicpile_roll_service::{roll_predraw_store, test_support, AppState};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::Barrier;

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

fn seq() -> serde_json::Value {
    json!({"face_landings": [1, 2], "resolving_face": 2, "direct_face": 3})
}

#[tokio::test]
async fn upsert_and_get_round_trip() {
    let (state, _guard) = database().await;
    let (_token, _csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "predraw-upsert").await;

    let client = state.pool.get().await.unwrap();
    roll_predraw_store::upsert(
        &client,
        user_id,
        "fresh",
        None,
        42,
        6,
        10,
        Some(20),
        &seq(),
    )
    .await
    .unwrap();

    let row = roll_predraw_store::get(&client, user_id, "fresh")
        .await
        .unwrap()
        .expect("row present");
    assert_eq!(row.user_id, user_id);
    assert_eq!(row.branch, "fresh");
    assert_eq!(row.source_offer, None);
    assert_eq!(row.pool_version, 42);
    assert_eq!(row.die, 6);
    assert_eq!(row.thread_id, 10);
    assert_eq!(row.issue_id, Some(20));
    assert_eq!(row.sequence, seq());
    assert!(!row.armed);
}

#[tokio::test]
async fn upsert_replaces_existing_branch() {
    let (state, _guard) = database().await;
    let (_token, _csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "predraw-replace").await;

    let client = state.pool.get().await.unwrap();
    roll_predraw_store::upsert(&client, user_id, "liked", Some(7), 1, 4, 11, None, &seq())
        .await
        .unwrap();
    roll_predraw_store::upsert(&client, user_id, "liked", Some(9), 2, 5, 12, None, &seq())
        .await
        .unwrap();

    let row = roll_predraw_store::get(&client, user_id, "liked").await.unwrap().unwrap();
    assert_eq!(row.source_offer, Some(9));
    assert_eq!(row.pool_version, 2);
    assert_eq!(row.die, 5);
    assert_eq!(row.thread_id, 12);
}

#[tokio::test]
async fn arm_sets_one_branch_and_deletes_siblings() {
    let (state, _guard) = database().await;
    let (_token, _csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "predraw-arm").await;

    let client = state.pool.get().await.unwrap();
    for branch in ["fresh", "liked", "not_liked"] {
        roll_predraw_store::upsert(&client, user_id, branch, None, 1, 4, 10, None, &seq())
            .await
            .unwrap();
    }

    roll_predraw_store::arm(&client, user_id, "liked").await.unwrap();

    let rows = roll_predraw_store::list_for_user(&client, user_id).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].branch, "liked");
    assert!(rows[0].armed);
}

#[tokio::test]
async fn take_armed_is_single_use() {
    let (state, _guard) = database().await;
    let (_token, _csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "predraw-take").await;

    let client = state.pool.get().await.unwrap();
    roll_predraw_store::upsert(&client, user_id, "fresh", None, 1, 4, 10, None, &seq())
        .await
        .unwrap();
    roll_predraw_store::arm(&client, user_id, "fresh").await.unwrap();

    // Two concurrent callers: exactly one gets the row.
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let state = state.clone();
        let barrier = barrier.clone();
        handles.push(tokio::spawn(async move {
            let client = state.pool.get().await.unwrap();
            barrier.wait().await;
            roll_predraw_store::take_armed(&client, user_id).await.unwrap()
        }));
    }
    let mut got = 0;
    for h in handles {
        if h.await.unwrap().is_some() {
            got += 1;
        }
    }
    assert_eq!(got, 1);

    // Second take returns nothing.
    let client = state.pool.get().await.unwrap();
    assert!(roll_predraw_store::take_armed(&client, user_id).await.unwrap().is_none());
}

#[tokio::test]
async fn clear_removes_all_branches() {
    let (state, _guard) = database().await;
    let (_token, _csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "predraw-clear").await;

    let client = state.pool.get().await.unwrap();
    for branch in ["fresh", "liked"] {
        roll_predraw_store::upsert(&client, user_id, branch, None, 1, 4, 10, None, &seq())
            .await
            .unwrap();
    }
    roll_predraw_store::clear(&client, user_id).await.unwrap();
    let rows = roll_predraw_store::list_for_user(&client, user_id).await.unwrap();
    assert!(rows.is_empty());
}

#[tokio::test]
async fn migration_applies_on_existing_db() {
    // reset_for_test already applied migrations; just ensure table exists.
    let (state, _guard) = database().await;
    let client = state.pool.get().await.unwrap();
    let n: i64 = client
        .query_one("SELECT count(*) FROM public.roll_predraws", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(n, 0);
}
PY
echo created