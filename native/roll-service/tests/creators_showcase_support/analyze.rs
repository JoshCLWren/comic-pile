//! Refresh planner statistics after showcase fixtures seed (#8368 pattern).
//! The DML-only test role cannot ANALYZE tables it does not own (PostgreSQL
//! only warns and skips it), so without this an unanalyzed fixture can be
//! nested-looped far past the request deadline.

use comicpile_roll_service::test_support;

pub(super) async fn analyze_showcase_fixture() {
    let (admin, admin_connection) = tokio_postgres::connect(
        &test_support::process_admin_url(),
        tokio_postgres::NoTls,
    )
    .await
    .expect("admin analyze connection");
    tokio::spawn(async move {
        let _ = admin_connection.await;
    });
    admin
        .batch_execute("ANALYZE")
        .await
        .expect("analyze showcase fixture");
    drop(admin);
}
