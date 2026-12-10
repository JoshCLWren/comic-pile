#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_migrate::connect;

#[tokio::test]
async fn probe_scratch_urls() {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL").unwrap();
    let name = "migrate_test_probe_6";
    let admin = connect(&url).await.unwrap();
    admin.batch_execute(&format!("CREATE DATABASE {name}")).await.unwrap();
    let (head, _) = url.rsplit_once('/').unwrap();
    let scratch_url = format!("{head}/{name}");
    println!("ADMIN URL: {url}");
    println!("SCRATCH URL: {scratch_url}");
    let config: tokio_postgres::Config = scratch_url.parse().unwrap();
    println!("SCRATCH SSLMODE: {:?}", config.get_ssl_mode());
    let result = connect(&scratch_url).await;
    match result {
        Ok(_) => println!("CONNECT OK"),
        Err(e) => println!("CONNECT ERR: {e}"),
    }
    let admin = connect(&url).await.unwrap();
    admin.batch_execute(&format!("DROP DATABASE {name} WITH (FORCE)")).await.unwrap();
}
