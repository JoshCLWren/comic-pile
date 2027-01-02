//! The table and function shape #8272 release 2 removed.
//!
//! Release 2 drops both `recommendation_context` JSON columns and replaces the
//! three archive functions that named them. Tests that run the shipped
//! release-1 SQL put that shape back first, using the function text from the
//! migrations that shipped it, and return to the current shape afterwards.

// Each test file loads its own copy and uses a different part of it.
#![allow(dead_code)]

use std::sync::Arc;

use comicpile_roll_service::{test_support, AppState};
use tokio::sync::MutexGuard;

const RELEASE_ONE_SQL: &str = include_str!(
    "../../../migrate/migrations/U1798775356__recommendation_context_typed_storage.sql"
);
const ARCHIVE_IDS_SQL: &str = include_str!(
    "../../../migrate/migrations/U1798786399__fk_reader_history_events_archive_ids.sql"
);
pub const RELEASE_TWO_SQL: &str = include_str!(
    "../../../migrate/migrations/U1798887934__drop_recommendation_context_json_columns.sql"
);

const TABLES: [&str; 2] = ["events", "reader_history_events_archive"];

/// Cut one `CREATE OR REPLACE FUNCTION` statement out of a shipped migration.
fn function_sql(migration: &str, name: &str) -> String {
    let start = migration
        .find(&format!("CREATE OR REPLACE FUNCTION public.{name}("))
        .expect("function start in migration");
    let rest = &migration[start..];
    let end_marker = "\n$$;";
    let dollar = rest.find("AS $").expect("function body start");
    let tag_start = dollar + "AS ".len();
    let tag_len = rest[tag_start + 1..].find('$').expect("dollar tag end") + 2;
    let tag = &rest[tag_start..tag_start + tag_len];
    let end_marker = if tag == "$$" {
        end_marker.to_string()
    } else {
        format!("\n{tag};")
    };
    let end = rest.find(&end_marker).expect("function end in migration");
    rest[..end + end_marker.len()].to_string()
}

/// A connection as the schema owner, for DDL such as running a migration.
pub async fn owner() -> tokio_postgres::Client {
    let (client, connection) = tokio_postgres::connect(
        &test_support::process_admin_url(),
        tokio_postgres::NoTls,
    )
    .await
    .expect("connect as the schema owner");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
}

/// A reset test database with the release-1 shape restored.
pub async fn release_one_database() -> (Arc<AppState>, MutexGuard<'static, ()>) {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    restore_release_one_shape().await;
    (state, guard)
}

/// Put the release-1 shape back: both JSON columns and the functions that used them.
pub async fn restore_release_one_shape() {
    let client = owner().await;
    for table in TABLES {
        client
            .batch_execute(&format!(
                "ALTER TABLE public.{table} ADD COLUMN IF NOT EXISTS recommendation_context json"
            ))
            .await
            .expect("restore the JSON column");
    }
    for (migration, name) in [
        (ARCHIVE_IDS_SQL, "reader_history_archive_typed"),
        (ARCHIVE_IDS_SQL, "reader_history_events_archive_immutable"),
        (RELEASE_ONE_SQL, "reader_history_events_row_json"),
    ] {
        client
            .batch_execute(&function_sql(migration, name))
            .await
            .expect("restore a release-1 function");
    }
}

/// Return to the current shape, so a shared test database stays canonical.
pub async fn return_to_current_shape() {
    let client = owner().await;
    for table in TABLES {
        client
            .batch_execute(&format!(
                "ALTER TABLE public.{table} DROP COLUMN IF EXISTS recommendation_context"
            ))
            .await
            .expect("drop the JSON column");
    }
    for name in [
        "reader_history_archive_typed",
        "reader_history_events_archive_immutable",
        "reader_history_events_row_json",
    ] {
        client
            .batch_execute(&function_sql(RELEASE_TWO_SQL, name))
            .await
            .expect("restore a release-2 function");
    }
}
