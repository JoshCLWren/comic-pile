// Shared fixtures for global ComicVine mapping backfill tests.
//!
//! Provides helper functions and test data for the backfill migration tests.

use std::time::SystemTime;

/// Returns the current timestamp as a PostgreSQL-compatible value.
pub fn now() -> String {
    let duration = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    format!("TIMESTAMP '1970-01-01 00:00:00' + '{}' || ' seconds'", duration.as_secs())
}