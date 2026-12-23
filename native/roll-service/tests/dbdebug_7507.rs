#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_roll_service::test_support;

#[tokio::test]
async fn dbdebug() {
    let url = test_support::process_admin_url();
    println!("PROCURL={}", url);
    let (client, conn) = tokio_postgres::connect(&url, tokio_postgres::NoTls).await.expect("connect");
    let row = client.simple_query("SELECT 1").await.expect("simple");
    println!("simple ok: {:?}", row);
    drop(client);
    let _ = conn.await;
}
