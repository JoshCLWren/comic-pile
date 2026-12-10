#![allow(clippy::unwrap_used, clippy::expect_used)]
use comicpile_migrate::connect;

#[tokio::test]
async fn probe_scratch_from_shell() {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL").unwrap();
    for scratch in [
        "postgres://runner:runner@127.0.0.1:5432/migrate_test_probe_x",
        "postgres://runner:runner@127.0.0.1:5432/migrate_test_probe_y",
    ] {
        let result = connect(scratch).await;
        match result {
            Ok(_) => println!("OK   {scratch}"),
            Err(e) => println!("ERR  {scratch}  => {e}"),
        }
    }
    let _ = url;
}
