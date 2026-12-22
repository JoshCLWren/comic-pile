//! #7779 (C1): the shared 1,000-series fixture reports snapshot loads and
//! bytes for one request through the router.
//!
//! Today's numbers are recorded, not asserted against the READ_ONCE_PLAN
//! budget: the plan's child issues tighten them one route at a time. Two
//! identical requests must already report identical loads and bytes, because
//! the fixture is deterministic.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use snapshot_loads::Library;

const ELIGIBLE: &str = "/api/v2/roll/eligible-issue-ids";

#[tokio::test]
async fn roll_eligible_ids_records_stable_snapshot_loads_and_bytes() {
    let library = Library::start().await;
    let first = library.get(ELIGIBLE).await;
    assert_eq!(first.status, StatusCode::OK, "{:?}", first.body);
    let second = library.get(ELIGIBLE).await;
    assert_eq!(second.status, StatusCode::OK, "{:?}", second.body);

    eprintln!(
        "#7779 GET roll eligible ids: loads={} bytes={} elapsed={:?} (second request {:?})",
        first.snapshot.loads, first.snapshot.bytes, first.elapsed, second.elapsed
    );
    assert!(
        first.snapshot.loads > 0,
        "the request must load the snapshot"
    );
    assert!(
        first.snapshot.bytes > 0,
        "the snapshot must return payload bytes"
    );
    assert_eq!(
        first.snapshot, second.snapshot,
        "two identical requests report identical loads and bytes"
    );
}

#[tokio::test]
async fn roll_eligible_ids_stay_within_the_read_once_budget() {
    let library = Library::start().await;
    let measured = library.assert_read_once(ELIGIBLE).await;
    eprintln!("eligible ids: {:?}", measured.snapshot);
}
