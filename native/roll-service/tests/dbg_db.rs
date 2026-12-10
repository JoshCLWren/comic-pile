#![allow(clippy::unwrap_used, clippy::expect_used)]
#[tokio::test]
async fn dbg_db() {
    let url = std::env::var("RUST_ROLL_TEST_DATABASE_URL").unwrap();
    println!("BASE URL: {}", url);
    let admin = comicpile_roll_service::test_support::process_admin_url();
    println!("ADMIN URL: {}", admin);
    let restricted = comicpile_roll_service::test_support::database_url().await;
    println!("RESTRICTED URL: {}", restricted);
    let cfg = comicpile_roll_service::config::Config::from_lookup(|k| match k {
        "RUST_ROLL_DATABASE_URL" => Some(restricted.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("x".into()),
        "RUST_ROLL_POOL_SIZE" => Some("1".into()),
        _ => None,
    }).unwrap();
    let state = std::sync::Arc::new(comicpile_roll_service::test_support::test_app_state(cfg));
    match comicpile_roll_service::db::checkout(&state).await {
        Ok(_) => println!("CHECKOUT OK"),
        Err(e) => println!("CHECKOUT ERR: {:?}", e),
    }
}
