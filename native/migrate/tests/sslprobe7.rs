#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_migrate::connect;
use tokio_postgres::Client;

#[tokio::test]
async fn probe_scratch_direct() {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL").unwrap();
    let name = "migrate_test_probe_7";
    let admin = connect(&url).await.unwrap();
    admin.batch_execute(&format!("CREATE DATABASE {name}")).await.unwrap();
    let (head, _) = url.rsplit_once('/').unwrap();
    let scratch_url = format!("{head}/{name}");
    let config: tokio_postgres::Config = scratch_url.parse().unwrap();
    println!("SSLMODE: {:?}", config.get_ssl_mode());
    let result = config
        .connect(postgres_native_tls::MakeTlsConnector::new(native_tls::TlsConnector::new().unwrap()))
        .await;
    match result {
        Ok((client, conn)) => {
            tokio::spawn(conn);
            let row: String = client.query_one("select 1", &[]).await.unwrap().get(0);
            println!("DIRECT OK {row}");
        }
        Err(e) => println!("DIRECT ERR: {e:?}"),
    }
    let client = connect(&scratch_url).await;
    match client {
        Ok(c) => {
            let row: String = c.query_one("select 1", &[]).await.unwrap().get(0);
            println!("HELPER OK {row}");
        }
        Err(e) => println!("HELPER ERR: {e}"),
    }
    let admin = connect(&url).await.unwrap();
    admin.batch_execute(&format!("DROP DATABASE {name} WITH (FORCE)")).await.unwrap();
}
