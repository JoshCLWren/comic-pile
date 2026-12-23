#[tokio::test]
async fn debug_db() {
    let url = "postgresql://postgres:postgres@localhost/native_auth_test_ptest_1797994113_55530";
    println!("URL={}", url);
    let state = comicpile_roll_service::test_support::test_app_state(
        comicpile_roll_service::config::Config::from_lookup(|k| match k {
            "RUST_ROLL_DATABASE_URL" => Some(url.to_string()),
            "RUST_ROLL_JWT_SECRET" => Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into()),
            _ => None,
        }).unwrap()
    );
    match comicpile_roll_service::db::checkout(&state).await {
        Ok(_) => println!("CHECKOUT OK"),
        Err(e) => println!("CHECKOUT ERR: {:?}", e),
    }
}
