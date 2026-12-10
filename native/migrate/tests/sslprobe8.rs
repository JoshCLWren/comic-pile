#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_migrate::connect;

#[tokio::test]
async fn probe_admin_direct() {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL").unwrap();
    let config: tokio_postgres::Config = url.parse().unwrap();
    println!("ADMIN SSLMODE: {:?}", config.get_ssl_mode());
    let result = config
        .connect(postgres_native_tls::MakeTlsConnector::new(native_tls::TlsConnector::new().unwrap()))
        .await;
    match result {
        Ok((client, conn)) => {
            tokio::spawn(conn);
            let row: String = client.query_one("select 1", &[]).await.unwrap().get(0);
            println!("ADMIN DIRECT OK {row}");
        }
        Err(e) => println!("ADMIN DIRECT ERR: {e:?}"),
    }
    let client = connect(&url).await;
    match client {
        Ok(c) => println!("ADMIN HELPER OK"),
        Err(e) => println!("ADMIN HELPER ERR: {e}"),
    }
}
