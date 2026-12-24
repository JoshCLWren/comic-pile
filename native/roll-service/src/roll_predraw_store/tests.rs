//! Integration tests for the pre-drawn roll repository (#7507).
//!
//! Every repository function is exercised against the canonical schema,
//! including `arm` deleting the sibling branches and `take_armed` being
//! single-use under two concurrent callers.

use super::{SequenceJson, PredrawRow};
use crate::{db, test_support, AppState};
use std::sync::Arc;

const USER_ID: i64 = 1;

fn sample_sequence() -> SequenceJson {
    SequenceJson {
        face_landings: vec![1, 2, 3],
        resolving_face: 2,
        direct_face: 3,
    }
}

/// A fixture holding a test database and an authenticated state, skipping when
/// no disposable PostgreSQL is configured.
struct Fixture {
    state: Arc<AppState>,
    /// Serializes this test with every other canonical-schema test.
    _db: tokio::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    async fn start() -> Option<Self> {
        let state = test_support::test_state(2).await?;
        let guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("seed connection");
        connection
            .execute("INSERT INTO users (id, username, password_changed_at) VALUES ($1, $2, to_timestamp(0))",
                &[&(USER_ID as i32), &"predraw-test-user".to_string()])
            .await
            .expect("seed predraw user row");
        drop(connection);
        Some(Self {
            state,
            _db: guard,
        })
    }
}

#[tokio::test]
async fn upsert_inserts_new_rows_and_replaces_existing_ones() {
    let Some(fixture) = Fixture::start().await else { return };
    let state = &fixture.state;

    let conn = db::checkout(state).await.expect("test connection");
    let inserted = upsert(&conn, USER_ID, "fresh", None, 3, 6, 42, Some(99), &sample_sequence())
        .await
        .expect("upsert insert");
    assert_eq!(inserted.user_id, USER_ID);
    assert_eq!(inserted.branch, "fresh");
    assert_eq!(inserted.source_offer, None);
    assert_eq!(inserted.pool_version, 3);
    assert_eq!(inserted.die, 6);
    assert_eq!(inserted.thread_id, 42);
    assert_eq!(inserted.issue_id, Some(99));
    assert!(!inserted.armed, "a new pre-draw starts un-armed");

    // A second upsert on the same branch replaces the first row.
    let replaced = upsert(&conn, USER_ID, "fresh", Some(77), 5, 8, 43, None, &sample_sequence())
        .await
        .expect("upsert replace");
    assert_eq!(replaced.source_offer, Some(77));
    assert_eq!(replaced.pool_version, 5);
    assert_eq!(replaced.die, 8);
    assert_eq!(replaced.thread_id, 43);
    assert_eq!(replaced.issue_id, None);
}

#[tokio::test]
async fn get_returns_the_row_or_none_for_missing_branches() {
    let Some(fixture) = Fixture::start().await else { return };
    let state = &fixture.state;

    let conn = db::checkout(state).await.expect("test connection");
    let missing = get(&conn, USER_ID, "liked")
        .await
        .expect("get on an empty table");
    assert!(missing.is_none(), "an un-seeded branch is absent");

    upsert(&conn, USER_ID, "liked", Some(12), 1, 4, 7, None, &sample_sequence())
        .await
        .expect("upsert for get");
    let found = get(&conn, USER_ID, "liked")
        .await
        .expect("get on a seeded branch")
        .expect("the seeded branch exists");
    assert_eq!(found.branch, "liked");
    assert_eq!(found.source_offer, Some(12));
    assert_eq!(found.sequence, sample_sequence());

    let other = get(&conn, USER_ID, "snooze")
        .await
        .expect("get on a different branch");
    assert!(other.is_none(), "only the seeded branch is present");
}

#[tokio::test]
async fn arm_marks_one_branch_and_deletes_the_sibling_branches() {
    let Some(fixture) = Fixture::start().await else { return };
    let state = &fixture.state;

    let conn = db::checkout(state).await.expect("test connection");
    for branch in ["fresh", "liked", "not_liked", "snooze"] {
        upsert(&conn, USER_ID, branch, None, 1, 6, 5, None, &sample_sequence())
            .await
            .expect("upsert each branch");
    }
    arm(&conn, USER_ID, "not_liked")
        .await
        .expect("arm not_liked");

    let armed = get(&conn, USER_ID, "not_liked")
        .await
        .expect("get armed branch")
        .expect("the armed branch still exists");
    assert!(armed.armed, "the named branch is armed");

    for branch in ["fresh", "liked", "snooze"] {
        let sibling = get(&conn, USER_ID, branch)
            .await
            .expect("get sibling branch");
        assert!(sibling.is_none(), "the {branch} sibling was deleted");
    }
}

#[tokio::test]
async fn take_armed_returns_the_row_once_and_is_single_use() {
    let Some(fixture) = Fixture::start().await else { return };
    let state = &fixture.state;

    let conn = db::checkout(state).await.expect("test connection");
    upsert(&conn, USER_ID, "liked", Some(3), 2, 6, 11, None, &sample_sequence())
        .await
        .expect("upsert for take");
    arm(&conn, USER_ID, "liked")
        .await
        .expect("arm for take");

    let first = take_armed(&conn, USER_ID)
        .await
        .expect("first take_armed")
        .expect("the armed row is returned");
    assert_eq!(first.branch, "liked");
    assert!(first.armed);

    let second = take_armed(&conn, USER_ID)
        .await
        .expect("second take_armed");
    assert!(
        second.is_none(),
        "a taken pre-draw cannot be taken a second time"
    );
}

#[tokio::test]
async fn take_armed_is_single_use_under_two_concurrent_callers() {
    let Some(fixture) = Fixture::start().await else { return };
    let state = &fixture.state;

    // Seed exactly one armed row.
    {
        let conn = db::checkout(state).await.expect("seed connection");
        upsert(&conn, USER_ID, "snooze", Some(9), 4, 8, 21, Some(64), &sample_sequence())
            .await
            .expect("upsert for concurrency");
        arm(&conn, USER_ID, "snooze")
            .await
            .expect("arm for concurrency");
    }

    // Two callers race to take the same armed row. The pool size is 2, so
    // both get their own connection.
    let state_one = state.clone();
    let state_two = state.clone();
    let (one, two) = tokio::join!(
        async {
            let conn = db::checkout(&state_one).await.expect("first caller connection");
            take_armed(&conn, USER_ID).await
        },
        async {
            let conn = db::checkout(&state_two).await.expect("second caller connection");
            take_armed(&conn, USER_ID).await
        },
    );
    let one = one.expect("first caller take_armed");
    let two = two.expect("second caller take_armed");
    let taken = one.is_some() as u8 + two.is_some() as u8;
    assert_eq!(
        taken, 1,
        "exactly one concurrent caller takes the armed row (one={one:?}, two={two:?})"
    );
}

#[tokio::test]
async fn clear_deletes_every_branch_for_the_reader() {
    let Some(fixture) = Fixture::start().await else { return };
    let state = &fixture.state;

    let conn = db::checkout(state).await.expect("test connection");
    for branch in ["fresh", "liked", "not_liked", "snooze"] {
        upsert(&conn, USER_ID, branch, None, 1, 6, 5, None, &sample_sequence())
            .await
            .expect("upsert each branch before clear");
    }
    clear(&conn, USER_ID).await.expect("clear the reader");

    for branch in ["fresh", "liked", "not_liked", "snooze"] {
        let row = get(&conn, USER_ID, branch)
            .await
            .expect("get after clear");
        assert!(row.is_none(), "the {branch} branch was cleared");
    }
}

#[tokio::test]
async fn clear_leaves_other_readers_untouched() {
    let Some(fixture) = Fixture::start().await else { return };
    let state = &fixture.state;

    let conn = db::checkout(state).await.expect("test connection");
    connection_seed_two_users(&conn).await;

    upsert(&conn, 1, "fresh", None, 1, 6, 5, None, &sample_sequence())
        .await
        .expect("upsert reader one");
    upsert(&conn, 2, "fresh", None, 1, 6, 6, None, &sample_sequence())
        .await
        .expect("upsert reader two");

    clear(&conn, 1).await.expect("clear reader one");

    let one = get(&conn, 1, "fresh").await.expect("reader one get");
    assert!(one.is_none(), "reader one was cleared");
    let two = get(&conn, 2, "fresh").await.expect("reader two get");
    assert!(
        two.is_some(),
        "clear is owner-scoped and leaves reader two's row alone"
    );
}

/// Seed a second reader for owner-scoping tests.
async fn connection_seed_two_users(conn: &deadpool_postgres::Object) {
    conn.execute(
        "INSERT INTO users (id, username, password_changed_at) VALUES ($1, $2, to_timestamp(0))",
        &[&2, &"predraw-test-user-two".to_string()],
    )
    .await
    .expect("seed second predraw user row");
}
