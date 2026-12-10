#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

#[tokio::test]
async fn probe_create_database() {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL").unwrap();
    let name = format!("migrate_test_probe_{}", NEXT.fetch_add(1, Ordering::SeqCst));
    let admin = connect(&url).await.unwrap();
    admin.batch_execute(&format!("CREATE DATABASE {name}")).await.unwrap();
    let (head, _) = url.rsplit_once('/').unwrap();
    let scratch_url = format!("{head}/{name}");
    let client = connect(&scratch_url).await;
    match client {
        Ok(c) => {
            let row: String = c.query_one("select version()", &[]).await.unwrap().get(0);
            println!("SCRATCH OK: {row}");
        }
        Err(e) => println!("SCRATCH ERR: {e}"),
    }
    let admin = connect(&url).await.unwrap();
    admin.batch_execute(&format!("DROP DATABASE {name} WITH (FORCE)")).await.unwrap();
}
