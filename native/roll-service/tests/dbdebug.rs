#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_roll_service::{config::Config, test_support, AppState};
use std::sync::Arc;

#[tokio::test]
async fn dbdebug() {
    let url = test_support::database_url().await;
    println!("DBURL={}", url);
    let state = Arc::new(test_support::test_app_state(Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        "RUST_ROLL_POOL_SIZE" => Some("2".into()),
        _ => None,
    }).unwrap()));
    let guard = test_support::reset_for_test(&state).await;
    let conn = comicpile_roll_service::db::checkout(&state).await;
    println!("CHECKOUT={:?}", conn.map(|_| "ok").map_err(|e| format!("{:?}", e)));
}
