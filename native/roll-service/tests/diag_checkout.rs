//! Temporary diagnostic: reproduce ensure_schema's checkout with full error output.
use comicpile_roll_service::{config::Config, test_support, AppState};
use std::sync::Arc;

#[tokio::test]
async fn diag_checkout() {
    let base = std::env::var("RUST_ROLL_TEST_DATABASE_URL").expect("url");
    println!("base={base}");

    // 1. Provision + database_url (the restricted URL the tests use).
    let restricted = test_support::database_url().await;
    println!("restricted_url={restricted}");

    // 2. Direct tokio-postgres connect with the restricted URL (no pool).
    let config: tokio_postgres::Config = restricted.parse().expect("parse");
    let tls = native_tls::TlsConnector::new().expect("tls");
    let connector = postgres_native_tls::MakeTlsConnector::new(tls);
    let (client, mut connection) = tokio::spawn(async move { config.connect(connector).await })
        .await
        .expect("spawn")
        .expect("direct connect");
    let row: (i64,) = client
        .query_one("SELECT 1", &[])
        .await
        .expect("direct query");
    println!("direct query ok: {:?}", row);
    drop(client);
    let _ = connection.await;

    // 3. AppState checkout via the same construction the harness uses.
    let url = test_support::process_admin_url();
    println!("admin_url={url}");
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            _ => None,
        })
        .unwrap(),
    ));
    match comicpile_roll_service::db::checkout(&state).await {
        Ok(_conn) => println!("checkout OK"),
        Err(err) => println!("checkout ERR: {err:?}"),
    }
}
