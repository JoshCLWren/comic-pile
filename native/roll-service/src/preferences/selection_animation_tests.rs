//! #8125: selection animation preference persistence and unlock gating.

use super::*;

async fn db_fixture() -> (
    std::sync::Arc<AppState>,
    tokio_postgres::Client,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .expect("disposable Postgres");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
        .batch_execute("INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2')")
        .await
        .expect("seed readers");
    (state, client, guard)
}

async fn seed_reads(client: &tokio_postgres::Client, user_id: i32, count: i32, series_count: i32) {
    for i in 0..series_count {
        let thread_id = (user_id * 1000) + i + 1;
        client
            .execute(
                "INSERT INTO threads (id, title, format, issues_remaining, queue_position, status, created_at, user_id)
                 VALUES ($1, $2, 'comic', 0, $3, 'active', NOW(), $4)",
                &[&thread_id, &format!("Series {i}"), &(i + 1), &user_id],
            )
            .await
            .expect("seed thread");
    }
    for i in 0..count {
        let thread_id = (user_id * 1000) + (i % series_count.max(1)) + 1;
        let issue_id = (user_id * 100000) + i + 1;
        client
            .execute(
                "INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
                 VALUES ($1, $2, $3, 'read', NOW(), NOW(), $4)",
                &[&issue_id, &thread_id, &format!("{i}"), &(i + 1)],
            )
            .await
            .expect("seed issue");
        client
            .execute(
                "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, issues_read)
                 VALUES ('rate', NOW(), $1, $2, $3, $4, 1)",
                &[&user_id, &thread_id, &issue_id, &format!("{i}")],
            )
            .await
            .expect("seed read event");
    }
}

#[tokio::test]
async fn default_preference_is_auto_and_unlocks_expose_history() {
    let (state, client, _db) = db_fixture().await;
    seed_reads(&client, 1, 12, 4).await;
    for _ in 0..2 {
        client
            .execute(
                "INSERT INTO events (type, timestamp, user_id, die, result)
                 VALUES ('roll', NOW(), 1, 6, 3)",
                &[],
            )
            .await
            .expect("seed roll");
    }

    let Json(read) = get_user_preferences(State(state), AuthenticatedUser::for_test(1))
        .await
        .expect("preferences read");

    assert_eq!(read.selection_animation_preference, "auto");
    assert_eq!(read.selection_animation_unlock.completed_reads, 12);
    assert_eq!(read.selection_animation_unlock.distinct_series_read, 4);
    assert_eq!(read.selection_animation_unlock.completed_roll_count, 2);
    assert_eq!(
        read.selection_animation_unlock.unlocked,
        vec!["die", "wheel", "longbox"]
    );
}

#[tokio::test]
async fn patch_persists_preference_and_empty_patch_keeps_it() {
    let (state, client, _db) = db_fixture().await;
    seed_reads(&client, 1, 10, 1).await; // unlocks longbox

    let Json(patched) = patch_user_preferences(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Json(UserPreferencesPatchRequest {
            selection_animation_preference: Some("longbox".to_string()),
            ..Default::default()
        }),
    )
    .await
    .expect("patch");

    assert_eq!(patched.selection_animation_preference, "longbox");
    let stored: Option<String> = client
        .query_one(
            "SELECT selection_animation_preference FROM user_preferences WHERE user_id = 1",
            &[],
        )
        .await
        .expect("row")
        .get(0);
    assert_eq!(stored.as_deref(), Some("longbox"));

    let Json(empty) = patch_user_preferences(
        State(state),
        AuthenticatedUser::for_test(1),
        Json(UserPreferencesPatchRequest::default()),
    )
    .await
    .expect("empty patch");
    assert_eq!(empty.selection_animation_preference, "longbox");
}

#[tokio::test]
async fn locked_preference_is_rejected_and_not_stored() {
    let (state, client, _db) = db_fixture().await;
    seed_reads(&client, 1, 1, 1).await; // longbox/deck/grid locked

    let err = patch_user_preferences(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Json(UserPreferencesPatchRequest {
            selection_animation_preference: Some("deck".to_string()),
            ..Default::default()
        }),
    )
    .await
    .expect_err("locked pref should fail");
    assert!(matches!(err, ApiError::Unprocessable(_)));

    let count: i64 = client
        .query_one("SELECT COUNT(*) FROM user_preferences WHERE user_id = 1", &[])
        .await
        .expect("count")
        .get(0);
    assert_eq!(count, 0, "rejected patch must not create a preference row");

    let Json(ok) = patch_user_preferences(
        State(state),
        AuthenticatedUser::for_test(1),
        Json(UserPreferencesPatchRequest {
            selection_animation_preference: Some("wheel".to_string()),
            ..Default::default()
        }),
    )
    .await
    .expect("wheel is unlocked");
    assert_eq!(ok.selection_animation_preference, "wheel");
}

#[tokio::test]
async fn invalid_preference_is_rejected() {
    let (state, _client, _db) = db_fixture().await;
    let err = patch_user_preferences(
        State(state),
        AuthenticatedUser::for_test(1),
        Json(UserPreferencesPatchRequest {
            selection_animation_preference: Some("spinny".to_string()),
            ..Default::default()
        }),
    )
    .await
    .expect_err("invalid pref should fail");
    assert!(matches!(err, ApiError::BadRequest(_)));
}
