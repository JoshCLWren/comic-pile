#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Shared test helpers for the series-mapping HTTP regression suite.
//!
//! Kept here (instead of inlined in every integration test) so the read-only
//! preview contract is asserted in one place and each test file stays under
//! the source-size ratchet.

use comicpile_roll_service::AppState;
use std::sync::Arc;

/// Assert a preview endpoint performed no durable writes: no series mappings,
/// issue mappings, identities or commit receipts may be created by a read-only
/// preview.
pub async fn assert_no_mapping_writes(state: &Arc<AppState>) {
    let connection = state.pool.get().await.unwrap();
    for (sql, label) in [
        (
            "SELECT count(*) FROM thread_external_series_mappings",
            "series mappings",
        ),
        (
            "SELECT count(*) FROM issue_external_identity_mappings",
            "issue mappings",
        ),
        ("SELECT count(*) FROM external_identities", "identities"),
        (
            "SELECT count(*) FROM catalog_commit_receipts",
            "commit receipts",
        ),
    ] {
        let count: i64 = connection.query_one(sql, &[]).await.unwrap().get(0);
        assert_eq!(count, 0, "{label} must stay empty after a preview");
    }
}
