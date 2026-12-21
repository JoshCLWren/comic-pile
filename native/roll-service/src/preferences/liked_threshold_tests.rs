//! #7504: the per-reader liked threshold on GET and PATCH
//! `/api/v2/users/me/preferences`, against the canonical test schema.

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

async fn patch(
    state: &std::sync::Arc<AppState>,
    user_id: i32,
    liked_threshold: f64,
) -> Result<UserPreferencesResponse, ApiError> {
    patch_user_preferences(
        State(state.clone()),
        AuthenticatedUser::for_test(user_id),
        Json(UserPreferencesPatchRequest {
            liked_threshold: Some(liked_threshold),
            ..Default::default()
        }),
    )
    .await
    .map(|Json(body)| body)
}

async fn stored(client: &tokio_postgres::Client, user_id: i32) -> Option<f64> {
    client
        .query_opt(
            "SELECT liked_threshold::float8 FROM user_preferences WHERE user_id=$1",
            &[&user_id],
        )
        .await
        .expect("stored threshold")
        .map(|row| row.get(0))
}

#[tokio::test]
async fn an_unset_reader_reads_the_four_point_zero_default_without_a_row() {
    let (state, client, _db) = db_fixture().await;
    let Json(read) = get_user_preferences(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("preferences read");
    assert_eq!(read.liked_threshold, 4.0);
    assert_eq!(
        liked_threshold(&client, 1).await.expect("threshold"),
        DEFAULT_LIKED_THRESHOLD
    );
    // An empty patch reads only and never creates a preference row.
    let Json(empty) = patch_user_preferences(
        State(state),
        AuthenticatedUser::for_test(1),
        Json(UserPreferencesPatchRequest::default()),
    )
    .await
    .expect("empty patch");
    assert_eq!(empty.liked_threshold, 4.0);
    assert_eq!(empty.default_reading_list_mode, "strict");
    assert_eq!(stored(&client, 1).await, None);
}

#[tokio::test]
async fn patch_accepts_both_edges_and_rejects_out_of_range_or_off_step_values() {
    let (state, client, _db) = db_fixture().await;
    for refused in [0.4, 5.1, 0.0, 3.3, 4.25, f64::NAN, f64::INFINITY] {
        let result = patch(&state, 1, refused).await;
        assert!(
            matches!(result, Err(ApiError::Unprocessable(_))),
            "{refused} must return 422: {result:?}"
        );
    }
    // A refused value never writes a row.
    assert_eq!(stored(&client, 1).await, None);

    for accepted in [0.5, 5.0, 3.0] {
        let body = patch(&state, 1, accepted).await.expect("accepted threshold");
        assert_eq!(body.liked_threshold, accepted);
        assert_eq!(stored(&client, 1).await, Some(accepted));
    }
    let Json(read) = get_user_preferences(State(state), AuthenticatedUser::for_test(1))
        .await
        .expect("preferences read");
    assert_eq!(read.liked_threshold, 3.0);
}

#[tokio::test]
async fn the_column_check_refuses_what_the_handler_refuses() {
    let (_state, client, _db) = db_fixture().await;
    for refused in ["0.4", "5.1", "3.3"] {
        let result = client
            .execute(
                &format!(
                    "INSERT INTO user_preferences (user_id, liked_threshold, created_at, updated_at) \
                     VALUES (1, {refused}, NOW(), NOW())"
                ),
                &[],
            )
            .await;
        assert!(result.is_err(), "column check must refuse {refused}");
    }
}

#[tokio::test]
async fn each_field_patch_keeps_the_other_field() {
    let (state, _client, _db) = db_fixture().await;
    patch(&state, 1, 3.5).await.expect("threshold patch");
    let Json(mode) = patch_user_preferences(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Json(UserPreferencesPatchRequest {
            default_reading_list_mode: Some("loose".to_string()),
            ..Default::default()
        }),
    )
    .await
    .expect("mode patch");
    assert_eq!(mode.liked_threshold, 3.5, "mode patch keeps the threshold");
    let after = patch(&state, 1, 2.0).await.expect("second threshold patch");
    assert_eq!(after.default_reading_list_mode, "loose", "threshold patch keeps the mode");
    assert_eq!(after.liked_threshold, 2.0);
}

#[tokio::test]
async fn two_readers_keep_independent_thresholds() {
    let (state, client, _db) = db_fixture().await;
    patch(&state, 1, 3.0).await.expect("reader 1 threshold");
    patch(&state, 2, 4.5).await.expect("reader 2 threshold");
    assert_eq!(liked_threshold(&client, 1).await.expect("reader 1"), 3.0);
    assert_eq!(liked_threshold(&client, 2).await.expect("reader 2"), 4.5);
    patch(&state, 1, 1.5).await.expect("reader 1 change");
    assert_eq!(liked_threshold(&client, 2).await.expect("reader 2 unchanged"), 4.5);
}
