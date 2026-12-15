//! Fixture setup for `ambient_cover_pool_http`, split out so the suite stays under its
//! file-size cap with its #7090-pattern register budget in place.

use super::*;

pub(super) async fn setup_user(prefix: &str) -> Session {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("3".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let (token, owner) = register(&state, prefix).await;
    (state, token, owner, guard)
}

/// Register one more reader in the already-reset test database.
///
/// A second `setup_user` would deadlock on the suite-wide `DB_LOCK` (it is not
/// reentrant) and truncate the rows the first reader's pool depends on, so
/// multi-reader tests register against the state they already hold.
pub(super) async fn register(state: &Arc<AppState>, prefix: &str) -> (String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, _csrf, id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(state, &username).await;
    (token, id)
}
