use super::*;
use crate::{db, test_support};
use std::sync::Arc;

fn sample_sequence(direct_face: usize) -> OfferSequence {
    OfferSequence {
        landings: vec![direct_face],
        resolving_face: direct_face,
        direct_face,
    }
}

fn predraw(
    user_id: i32,
    branch: PredrawBranch,
    thread_id: i32,
    issue_id: Option<i32>,
) -> RollPredraw {
    RollPredraw {
        user_id,
        branch,
        source_offer: None,
        pool_version: 7,
        die: 6,
        thread_id,
        issue_id,
        sequence: sample_sequence(2),
        armed: false,
    }
}

async fn seed_user_thread_issue(
    conn: &impl deadpool_postgres::GenericClient,
    suffix: &str,
) -> (i32, i32, i32) {
    let username = format!("predraw-{suffix}");
    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash, is_admin, created_at)
             VALUES ($1, $2, 'hash', false, NOW()) RETURNING id",
            &[&username, &format!("{username}@example.com")],
        )
        .await
        .expect("insert user")
        .get(0);
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, created_at, user_id, total_issues, reading_progress)
             VALUES ('Thread', 'issue', 1, 1, 'active', NOW(), $1, 1, 'in_progress') RETURNING id",
            &[&user_id],
        )
        .await
        .expect("insert thread")
        .get(0);
    let issue_id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
             VALUES ($1, '1', 1, 'unread', NOW()) RETURNING id",
            &[&thread_id],
        )
        .await
        .expect("insert issue")
        .get(0);
    (user_id, thread_id, issue_id)
}

async fn seed_roll_event(
    conn: &impl deadpool_postgres::GenericClient,
    user_id: i32,
    thread_id: i32,
) -> i32 {
    conn.query_one(
        "INSERT INTO events (type, user_id, selected_thread_id, die, result, timestamp)
         VALUES ('roll', $1, $2, 6, 1, NOW()) RETURNING id",
        &[&user_id, &thread_id],
    )
    .await
    .expect("insert event")
    .get(0)
}

#[tokio::test]
async fn upsert_and_get_round_trip() {
    let state = test_support::test_state(1).await.expect("test db");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("checkout");
    let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "upsert").await;
    let user = AuthenticatedUser::from_id(user_id);

    let mut row = predraw(user_id, PredrawBranch::Fresh, thread_id, Some(issue_id));
    row.source_offer = None;
    upsert(&conn, user, &row).await.expect("upsert");

    let loaded = get(&conn, user, PredrawBranch::Fresh)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(loaded, row);

    // upsert replaces the existing row
    let mut updated = row.clone();
    updated.pool_version = 9;
    updated.die = 8;
    updated.armed = true;
    updated.sequence = OfferSequence {
        landings: vec![1, 2],
        resolving_face: 2,
        direct_face: 3,
    };
    upsert(&conn, user, &updated).await.expect("upsert update");
    let loaded = get(&conn, user, PredrawBranch::Fresh)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(loaded, updated);
}

#[tokio::test]
async fn get_returns_none_when_missing() {
    let state = test_support::test_state(1).await.expect("test db");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("checkout");
    let (user_id, _, _) = seed_user_thread_issue(&conn, "get-none").await;
    let user = AuthenticatedUser::from_id(user_id);

    let loaded = get(&conn, user, PredrawBranch::Liked).await.expect("get");
    assert!(loaded.is_none());
}

#[tokio::test]
async fn arm_arms_selected_branch_and_deletes_siblings() {
    let state = test_support::test_state(1).await.expect("test db");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("checkout");
    let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "arm").await;
    let user = AuthenticatedUser::from_id(user_id);

    for branch in [
        PredrawBranch::Fresh,
        PredrawBranch::Liked,
        PredrawBranch::NotLiked,
        PredrawBranch::Snooze,
    ] {
        upsert(
            &conn,
            user,
            &predraw(user_id, branch, thread_id, Some(issue_id)),
        )
        .await
        .expect("upsert");
    }

    let armed = arm(&conn, user, PredrawBranch::Liked).await.expect("arm");
    assert!(armed);

    let liked = get(&conn, user, PredrawBranch::Liked)
        .await
        .expect("get")
        .expect("liked present");
    assert!(liked.armed);

    for branch in [
        PredrawBranch::Fresh,
        PredrawBranch::NotLiked,
        PredrawBranch::Snooze,
    ] {
        let row = get(&conn, user, branch).await.expect("get");
        assert!(row.is_none(), "{branch:?} should be deleted by arm()");
    }
}

#[tokio::test]
async fn arm_returns_false_when_branch_missing() {
    let state = test_support::test_state(1).await.expect("test db");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("checkout");
    let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "arm-missing").await;
    let user = AuthenticatedUser::from_id(user_id);

    upsert(
        &conn,
        user,
        &predraw(user_id, PredrawBranch::Fresh, thread_id, Some(issue_id)),
    )
    .await
    .expect("upsert");
    let armed = arm(&conn, user, PredrawBranch::Snooze).await.expect("arm");
    assert!(!armed);
    // existing other branch remains untouched when target missing
    let fresh = get(&conn, user, PredrawBranch::Fresh)
        .await
        .expect("get")
        .expect("fresh");
    assert!(!fresh.armed);
}

#[tokio::test]
async fn take_armed_returns_and_deletes_armed_row() {
    let state = test_support::test_state(1).await.expect("test db");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("checkout");
    let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "take").await;
    let user = AuthenticatedUser::from_id(user_id);

    let mut row = predraw(user_id, PredrawBranch::Snooze, thread_id, Some(issue_id));
    row.armed = true;
    upsert(&conn, user, &row).await.expect("upsert");

    let taken = take_armed(&conn, user).await.expect("take").expect("taken");
    assert_eq!(taken, row);

    let again = take_armed(&conn, user).await.expect("take again");
    assert!(again.is_none(), "take_armed must be single-use");
}

#[tokio::test]
async fn take_armed_is_single_use_under_two_concurrent_callers() {
    let state = test_support::test_state(2).await.expect("test db");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("checkout");
    let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "race").await;
    let user = AuthenticatedUser::from_id(user_id);

    let mut row = predraw(user_id, PredrawBranch::Fresh, thread_id, Some(issue_id));
    row.armed = true;
    upsert(&conn, user, &row).await.expect("upsert");

    let state_a: Arc<crate::AppState> = Arc::clone(&state);
    let state_b: Arc<crate::AppState> = Arc::clone(&state);
    let (a, b) = tokio::join!(
        async move {
            let conn = db::checkout(&state_a).await.expect("checkout a");
            take_armed(&conn, user).await.expect("take a")
        },
        async move {
            let conn = db::checkout(&state_b).await.expect("checkout b");
            take_armed(&conn, user).await.expect("take b")
        }
    );

    let got = [a, b].into_iter().flatten().collect::<Vec<_>>();
    assert_eq!(
        got.len(),
        1,
        "exactly one concurrent caller should consume the armed row"
    );
    assert_eq!(got[0], row);

    let conn = db::checkout(&state).await.expect("checkout");
    let remaining = take_armed(&conn, user).await.expect("take after race");
    assert!(remaining.is_none());
}

#[tokio::test]
async fn clear_removes_all_rows_for_user() {
    let state = test_support::test_state(1).await.expect("test db");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("checkout");
    let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "clear").await;
    let user = AuthenticatedUser::from_id(user_id);

    for branch in [PredrawBranch::Fresh, PredrawBranch::Liked] {
        upsert(
            &conn,
            user,
            &predraw(user_id, branch, thread_id, Some(issue_id)),
        )
        .await
        .expect("upsert");
    }
    // another user's row should not be deleted
    let (other_user_id, other_thread, other_issue) =
        seed_user_thread_issue(&conn, "clear-other").await;
    let other = AuthenticatedUser::from_id(other_user_id);
    upsert(
        &conn,
        other,
        &predraw(
            other_user_id,
            PredrawBranch::Fresh,
            other_thread,
            Some(other_issue),
        ),
    )
    .await
    .expect("upsert other");

    let deleted = clear(&conn, user).await.expect("clear");
    assert_eq!(deleted, 2);

    assert!(get(&conn, user, PredrawBranch::Fresh)
        .await
        .expect("get")
        .is_none());
    assert!(get(&conn, user, PredrawBranch::Liked)
        .await
        .expect("get")
        .is_none());
    assert!(get(&conn, other, PredrawBranch::Fresh)
        .await
        .expect("get other")
        .is_some());
}

#[tokio::test]
async fn upsert_accepts_source_offer_event() {
    let state = test_support::test_state(1).await.expect("test db");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("checkout");
    let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "source").await;
    let user = AuthenticatedUser::from_id(user_id);
    let event_id = seed_roll_event(&conn, user_id, thread_id).await;

    let mut row = predraw(user_id, PredrawBranch::Liked, thread_id, Some(issue_id));
    row.source_offer = Some(event_id);
    upsert(&conn, user, &row).await.expect("upsert");

    let loaded = get(&conn, user, PredrawBranch::Liked)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(loaded.source_offer, Some(event_id));
}
