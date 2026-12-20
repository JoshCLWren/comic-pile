//! #7528: the per-reader special faces switch on GET and PATCH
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
    request: UserPreferencesPatchRequest,
) -> UserPreferencesResponse {
    let Json(body) = patch_user_preferences(
        State(state.clone()),
        AuthenticatedUser::for_test(user_id),
        Json(request),
    )
    .await
    .expect("valid patch");
    body
}

fn switch(on: bool) -> UserPreferencesPatchRequest {
    UserPreferencesPatchRequest {
        special_faces_enabled: Some(on),
        ..Default::default()
    }
}

#[tokio::test]
async fn an_unset_reader_has_special_faces_off_without_a_row() {
    let (state, client, _db) = db_fixture().await;
    let Json(read) = get_user_preferences(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("preferences read");
    assert!(!read.special_faces_enabled);
    assert!(!special_faces_enabled(&client, 1).await.expect("switch"));
    let rows = client
        .query_one("SELECT COUNT(*) FROM user_preferences WHERE user_id=1", &[])
        .await
        .expect("row count");
    assert_eq!(rows.get::<_, i64>(0), 0, "a read never creates a row");
}

#[tokio::test]
async fn patch_turns_the_switch_on_and_off_and_keeps_other_preferences() {
    let (state, client, _db) = db_fixture().await;
    let first = patch(
        &state,
        1,
        UserPreferencesPatchRequest {
            default_reading_list_mode: Some("loose".to_string()),
            liked_threshold: Some(3.5),
            ..Default::default()
        },
    )
    .await;
    assert!(!first.special_faces_enabled, "a new row starts off");

    let on = patch(&state, 1, switch(true)).await;
    assert!(on.special_faces_enabled);
    assert_eq!(on.default_reading_list_mode, "loose");
    assert_eq!(on.liked_threshold, 3.5);
    assert!(special_faces_enabled(&client, 1).await.expect("switch"));

    // A patch that names only other fields keeps the switch as it is.
    let kept = patch(
        &state,
        1,
        UserPreferencesPatchRequest {
            liked_threshold: Some(4.5),
            ..Default::default()
        },
    )
    .await;
    assert!(kept.special_faces_enabled);

    let off = patch(&state, 1, switch(false)).await;
    assert!(!off.special_faces_enabled);
    assert_eq!(off.liked_threshold, 4.5);
    let Json(read) = get_user_preferences(State(state), AuthenticatedUser::for_test(1))
        .await
        .expect("preferences read");
    assert!(!read.special_faces_enabled);
}

#[tokio::test]
async fn the_switch_belongs_to_one_reader() {
    let (state, client, _db) = db_fixture().await;
    patch(&state, 1, switch(true)).await;
    assert!(special_faces_enabled(&client, 1).await.expect("reader 1"));
    assert!(!special_faces_enabled(&client, 2).await.expect("reader 2"));
    let Json(other) = get_user_preferences(State(state), AuthenticatedUser::for_test(2))
        .await
        .expect("reader 2 read");
    assert!(!other.special_faces_enabled);
}

#[test]
fn only_a_json_boolean_decodes_as_the_switch() {
    for bad in [
        serde_json::json!({"special_faces_enabled": "true"}),
        serde_json::json!({"special_faces_enabled": 1}),
        serde_json::json!({"special_faces_enabled": {"on": true}}),
    ] {
        assert!(
            serde_json::from_value::<UserPreferencesPatchRequest>(bad.clone()).is_err(),
            "{bad} must be refused"
        );
    }
    let ok: UserPreferencesPatchRequest =
        serde_json::from_value(serde_json::json!({"special_faces_enabled": true}))
            .expect("a boolean decodes");
    assert_eq!(ok.special_faces_enabled, Some(true));
}
