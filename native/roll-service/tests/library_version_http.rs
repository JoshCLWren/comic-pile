#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8403: the library version is one small authenticated read on the shared
//! 1,000-series fixture. It must not grow with the library, and a hand data
//! fix must move it. Requires `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use comicpile_roll_service::{router, test_support};
use tower::ServiceExt;

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use snapshot_loads::Library;

const PATH: &str = "/api/v2/libraryVersion";

/// Far below one materialized library, so a read that starts loading rows fails.
const VERSION_BYTE_CEILING: u64 = 4_000;

#[tokio::test]
async fn the_version_read_stays_tiny_and_moves_on_a_hand_fix() {
    let library = Library::start_counted().await;
    // The first read pays for connection and statement setup.
    let cold = library.get(PATH).await;
    assert_eq!(cold.status, StatusCode::OK, "{}", cold.body);

    let warm = library.get(PATH).await;
    assert_eq!(warm.status, StatusCode::OK, "{}", warm.body);
    warm.assert_wire_budget("library version, 1,000 series");
    assert!(
        warm.wire_bytes < VERSION_BYTE_CEILING,
        "the version read moved {} bytes",
        warm.wire_bytes
    );
    assert_eq!(warm.snapshot.loads, 0, "the library is not materialized");
    assert_eq!(warm.body["version"], cold.body["version"]);

    let client = library.state().pool.get().await.unwrap();
    client
        .execute(
            "UPDATE threads SET title = 'Fixed by hand' WHERE user_id = $1 AND queue_position = 1",
            &[&library.user_id()],
        )
        .await
        .unwrap();
    drop(client);
    let after = library.get(PATH).await;
    assert!(
        after.body["version"].as_i64() > warm.body["version"].as_i64(),
        "a hand fix moves the version: {} then {}",
        warm.body,
        after.body
    );
}

#[tokio::test]
async fn the_version_needs_a_session() {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _database = test_support::reset_for_test(&state).await;
    let request = Request::builder()
        .uri("/api/v2/libraryVersion")
        .body(Body::empty())
        .unwrap();
    let response = router(state).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
