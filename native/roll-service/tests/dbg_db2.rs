#![allow(clippy::unwrap_used, clippy::expect_used)]
#[tokio::test]
async fn dbg_db2() {
    let admin = comicpile_roll_service::test_support::process_admin_url();
    println!("ADMIN URL: {}", admin);
    let (client, conn) = tokio_postgres::connect(&admin, tokio_postgres::NoTls).await.unwrap();
    let handle = tokio::spawn(async move { let _ = conn.await; });
    let row = client.query_one("SELECT current_database(), current_user", &[]).await.unwrap();
    println!("DB/USER: {} / {}", row.get::<_,String>(0), row.get::<_,String>(1));
    handle.abort();
}
