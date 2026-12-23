#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_roll_service::{test_support, AppState};
use std::sync::Arc;

#[tokio::test]
async fn dbdebug() {
    let state = test_support::test_state(4).await.expect("state");
    println!("URL ok");
    let guard = test_support::reset_for_test(&state).await;
    println!("reset ok");
    let conn = state.pool.get().await;
    println!("pool get: {:?}", conn.is_ok());
    drop(guard);
}
