#![allow(clippy::unwrap_used)]
//! Temporary diagnostic: can tokio-postgres reach the test DB?
use comicpile_roll_service::test_support;
use std::sync::Arc;

#[tokio::test]
async fn tmp_can_connect_admin() {
    let url = test_support::required_test_admin_url();
    println!("ADMIN_URL={url}");
    let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls).await.unwrap();
    tokio::spawn(async move { let _ = connection.await; });
    let row = client.query_one("SELECT current_user, current_database()", &[]).await.unwrap();
    println!("ADMIN_OK user={} db={}", row.get::<_, String>(0), row.get::<_, String>(1));
    drop(client);
}

#[tokio::test]
async fn tmp_can_connect_admin_with_tls() {
    let url = test_support::required_test_admin_url();
    let tls = native_tls::TlsConnector::new().unwrap();
    match tokio_postgres::connect(&url, tokio_postgres_native_tls::MakeTlsConnector::new(tls)).await {
        Ok((client, connection)) => {
            tokio::spawn(async move { let _ = connection.await; });
            let row = client.query_one("SELECT current_user, current_database()", &[]).await.unwrap();
            println!("TLS_OK user={} db={}", row.get::<_, String>(0), row.get::<_, String>(1));
            drop(client);
        }
        Err(e) => println!("TLS_FAIL {e}"),
    }
}

#[tokio::test]
async fn tmp_can_connect_via_state() {
    let url = test_support::database_url().await;
    println!("RESTRICTED_URL={url}");
    let state = Arc::new(comicpile_roll_service::test_support::test_app_state(
        comicpile_roll_service::config::Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            _ => None,
        })
        .unwrap(),
    ));
    // reset_for_test -> reset -> ensure_schema -> db::checkout internally
    let _guard = test_support::reset_for_test(&state).await;
    println!("RESET_OK (checkout succeeded via reset_for_test)");
}
