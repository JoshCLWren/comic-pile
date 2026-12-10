//! Temporary diagnostic: minimal tokio-postgres connect.
use tokio_postgres::{Config, NoTls, Row};

#[tokio::test]
async fn diag_connect() {
    let url = std::env::var("RUST_ROLL_TEST_DATABASE_URL").expect("url");
    println!("url={url}");

    // Path A: parse + connect with NoTls.
    let config: Config = url.parse().expect("parse");
    println!("parsed: host={:?} db={:?}", config.get_hosts(), config.get_dbname());
    let (client, mut conn) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        config.connect(NoTls),
    )
    .await
    .expect("connect timeout")
    .expect("direct connect");
    let row: Row = client.query_one("SELECT 1", &[]).await.expect("query");
    println!("A ok: {:?}", row.get::<_, i32>(0));
    drop(client);
    let _ = conn.await;

    // Path B: same URL but explicit sslmode=disable appended.
    let url2 = format!("{url}&sslmode=disable");
    let config2: Config = url2.parse().expect("parse2");
    let (client2, mut conn2) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        config2.connect(NoTls),
    )
    .await
    .expect("connect2 timeout")
    .expect("direct connect2");
    let row2: Row = client2.query_one("SELECT 1", &[]).await.expect("query2");
    println!("B ok: {:?}", row2.get::<_, i32>(0));
    drop(client2);
    let _ = conn2.await;
    println!("done");
}
