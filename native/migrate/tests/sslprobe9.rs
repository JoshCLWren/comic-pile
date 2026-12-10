#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn with_database(url: &str, database: &str) -> String {
    let (head, _) = url.rsplit_once('/').expect("URL has a database path");
    format!("{head}/{database}")
}

#[tokio::test]
async fn probe_create() {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL").unwrap();
    let name = format!("migrate_test_{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
    let admin = connect(&url).await.unwrap();
    admin.batch_execute(&format!("CREATE DATABASE {name}")).await.unwrap();
    let scratch_url = with_database(&url, &name);
    println!("SCRATCH: {scratch_url}");
    let client = connect(&scratch_url).await;
    match client {
        Ok(_) => println!("OK"),
        Err(e) => println!("ERR: {e}"),
    }
    let admin = connect(&url).await.unwrap();
    admin.batch_execute(&format!("DROP DATABASE {name} WITH (FORCE)")).await.unwrap();
}
