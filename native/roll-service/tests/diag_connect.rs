//! Temporary diagnostic: granular connect steps.
use tokio_postgres::{Config, NoTls, Row};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diag_connect() {
    let url = std::env::var("RUST_ROLL_TEST_DATABASE_URL").expect("url");
    println!("url={url}");

    let config: Config = url.parse().expect("parse");

    // Step 1: raw TCP connect.
    let stream = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::net::TcpStream::connect("127.0.0.1:5432"),
    )
    .await
    .expect("tcp timeout")
    .expect("tcp connect");
    println!("step1 tcp ok");
    drop(stream);

    // Step 2: full connect with NoTls.
    let (client, mut conn) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        config.connect(NoTls),
    )
    .await
    .expect("connect timeout")
    .expect("direct connect");
    println!("step2 connect ok");
    let row: Row = client.query_one("SELECT 1", &[]).await.expect("query");
    println!("step3 query ok: {:?}", row.get::<_, i32>(0));
    drop(client);
    let _ = conn.await;
    println!("done");
}
