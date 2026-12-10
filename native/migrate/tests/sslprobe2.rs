#![allow(clippy::unwrap_used, clippy::expect_used)]

#[tokio::test]
async fn probe_connect_helper() {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL").unwrap();
    let config: tokio_postgres::Config = url.parse().unwrap();
    println!("ssl_mode: {:?}", config.get_ssl_mode());
    let tls = native_tls::TlsConnector::new().unwrap();
    let result = config
        .connect(postgres_native_tls::MakeTlsConnector::new(tls))
        .await;
    match result {
        Ok((client, conn)) => {
            tokio::spawn(conn);
            let row: String = client
                .query_one("select version()", &[])
                .await
                .unwrap()
                .get(0);
            println!("OK: {row}");
        }
        Err(e) => println!("ERR: {e:?}"),
    }

    let client = comicpile_migrate::connect(&url).await;
    match client {
        Ok(client) => {
            let row: String = client
                .query_one("select version()", &[])
                .await
                .unwrap()
                .get(0);
            println!("HELPER OK: {row}");
        }
        Err(e) => println!("HELPER ERR: {e}"),
    }
}
