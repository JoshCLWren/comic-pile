#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_migrate::connect;

fn with_database(url: &str, database: &str) -> String {
    let (head, _) = url.rsplit_once('/').expect("URL has a database path");
    format!("{head}/{database}")
}

#[tokio::test]
async fn probe_existing_scratch() {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL").unwrap();
    let scratch_url = with_database(&url, "migrate_test_probe_x");
    println!("SCRATCH: {scratch_url}");
    let result = connect(&scratch_url).await;
    match result {
        Ok(_) => println!("OK"),
        Err(e) => println!("ERR: {e}"),
    }
    // Direct parse and connect for comparison.
    let config: tokio_postgres::Config = scratch_url.parse().unwrap();
    println!("SSLMODE: {:?}", config.get_ssl_mode());
    let result2 = config
        .connect(postgres_native_tls::MakeTlsConnector::new(native_tls::TlsConnector::new().unwrap()))
        .await;
    println!("DIRECT: {:?}", result2.as_ref().map(|_| ()).map_err(|e| format!("{e:?}")));
    let admin = connect(&url).await.unwrap();
    admin.batch_execute("DROP DATABASE migrate_test_probe_x WITH (FORCE)").await.unwrap();
}
