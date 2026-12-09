#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_roll_service::test_support;
#[tokio::test]
async fn dbg_tpl() {
    let url = test_support::process_admin_url();
    println!("ADMIN_URL={}", url);
    let state = comicpile_roll_service::AppState::new(
        comicpile_roll_service::config::Config::from_lookup(|k| match k {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            _ => None,
        }).unwrap()
    ).unwrap();
    match state.pool.get().await {
        Ok(_) => println!("POOL_OK"),
        Err(e) => println!("POOL_ERR={:?}", e),
    }
}
