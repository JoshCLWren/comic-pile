use comicpile_roll_service::{config::Config, AppState};
use std::sync::Arc;
#[tokio::main]
async fn main() {
    let url = std::env::var("RUST_ROLL_TEST_DATABASE_URL").unwrap();
    let state = Arc::new(comicpile_roll_service::test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        }).unwrap(),
    ));
    match comicpile_roll_service::db::checkout(&state).await {
        Ok(conn) => {
            let row = conn.query_one("SELECT 1", &[]).await.unwrap();
            println!("OK: {}", row.get::<_, i32>(0));
        }
        Err(e) => println!("ERR: {:?}", e),
    }
}
