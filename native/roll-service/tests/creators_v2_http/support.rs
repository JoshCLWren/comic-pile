//! Fixture setup for `creators_v2_http`, split out so the suite stays under its
//! file-size cap with its #7090-pattern register budget in place.

use super::*;

pub(super) async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

pub(super) async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await
}

pub(super) async fn register_extra_user(
    state: &Arc<AppState>,
    prefix: &str,
) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    register_user(state, &username).await
}

/// Discovery contract assertions for the loader test, kept here so the suite
/// file stays at its size cap while the checks remain in the request path.
/// Not every suite that includes this support module calls every helper
/// (cf. `release_sync_graph_support`), so the unused-in-other-suites case is
/// allowed here rather than splitting a second single-caller module.
#[allow(dead_code)]
pub(super) fn assert_discovery_response(response: (StatusCode, Value), list: &Value) {
    let (status, discoveries) = response;
    assert_eq!(status, StatusCode::OK, "{discoveries:?}");
    // Validate discovery response structure
    assert_eq!(discoveries["views"].as_array().unwrap().len(), 7, "expected 7 views");
    assert_eq!(discoveries["minimum_reliable_sample"], 5);
    assert_eq!(discoveries["max_entries_per_view"], 10);
    // The shared coverage fields match the list endpoint; the list DTO adds
    // read/unread/upcoming fields the discovery contract does not carry.
    assert_eq!(
        discoveries["coverage"]["rated_issues_total"],
        list["coverage"]["rated_issues_total"]
    );
    assert_eq!(
        discoveries["coverage"]["rated_issues_with_creator_metadata"],
        list["coverage"]["rated_issues_with_creator_metadata"]
    );
    assert_eq!(
        discoveries["coverage"]["ratings_complete"],
        list["coverage"]["ratings_complete"]
    );
}
