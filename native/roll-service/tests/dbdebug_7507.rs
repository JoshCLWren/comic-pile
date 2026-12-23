#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_roll_service::test_support;

#[tokio::test]
async fn dbdebug() {
    println!("PROCDB={}", test_support::process_database_name());
    let state = test_support::test_state(4).await.expect("state");
    println!("state ok");
    let res = test_support::reset_for_test(&state).await;
    println!("reset ok");
    drop(res);
}
