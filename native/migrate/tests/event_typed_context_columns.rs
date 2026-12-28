#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed check for the typed `events` context columns (#7922, part of
//! #7602): the migration adds seven nullable columns with the agreed types,
//! the unique dice key index and six partial lookup indexes, and it applies
//! again without error on a database that already has them.
//!
//! These tests only need the post-migration state, so each one clones the
//! fully-migrated template (see `support/migrated_template.rs`).

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/migrated_template.rs"]
mod migrated_template;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("RUST_ROLL_TEST_DATABASE_URL"))
        .expect("MIGRATE_TEST_DATABASE_URL or RUST_ROLL_TEST_DATABASE_URL is required for migration runner tests");
    local_server::assert_local_server(&url);
    url
}

fn with_database(url: &str, database: &str) -> String {
    let (head, tail) = url.rsplit_once('/').expect("URL has a database path");
    format!(
        "{head}/{database}{}",
        tail.find('?').map_or("", |index| &tail[index..])
    )
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_event_ctx_cols_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        migrated_template::create_migrated(&admin_url(), &name).await;
        let url = with_database(&admin_url(), &name);
        Scratch { name, url }
    }

    async fn client(&self) -> Client {
        connect(&self.url).await.unwrap()
    }

    async fn drop_database(self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .await
            .unwrap();
    }
}

const MIGRATION: &str = include_str!("../migrations/U1798099651__event_typed_context_columns.sql");

/// Each new column, with the type `information_schema` reports for it.
const COLUMNS: [(&str, &str); 7] = [
    ("dice_command_key", "text"),
    ("issue_command_key", "text"),
    ("roll_offer_key", "text"),
    ("idempotency_key", "text"),
    ("event_source", "text"),
    ("undone_by_snapshot_id", "integer"),
    ("undo_of_issue_read_operation", "bigint"),
];

/// Each partial lookup index and the one column it covers.
const PARTIAL_INDEXES: [(&str, &str); 6] = [
    ("ix_events_issue_command_key", "issue_command_key"),
    ("ix_events_roll_offer_key", "roll_offer_key"),
    ("ix_events_idempotency_key", "idempotency_key"),
    ("ix_events_event_source", "event_source"),
    ("ix_events_undone_by_snapshot_id", "undone_by_snapshot_id"),
    (
        "ix_events_undo_of_issue_read_operation",
        "undo_of_issue_read_operation",
    ),
];

async fn index_definition(client: &Client, name: &str) -> String {
    client
        .query_one(
            "SELECT indexdef FROM pg_indexes WHERE schemaname = 'public' AND tablename = 'events' AND indexname = $1",
            &[&name],
        )
        .await
        .unwrap_or_else(|error| panic!("index {name} is missing: {error}"))
        .get(0)
}

#[tokio::test]
async fn adds_nullable_typed_columns_and_indexes_and_reruns() {
    let db = Scratch::create().await;
    let client = db.client().await;

    for (column, data_type) in COLUMNS {
        let row = client
            .query_one(
                "SELECT data_type, is_nullable, column_default FROM information_schema.columns
                 WHERE table_schema = 'public' AND table_name = 'events' AND column_name = $1",
                &[&column],
            )
            .await
            .unwrap_or_else(|error| panic!("column {column} is missing: {error}"));
        assert_eq!(row.get::<_, String>(0), data_type, "type of {column}");
        assert_eq!(row.get::<_, String>(1), "YES", "{column} must be nullable");
        assert_eq!(
            row.get::<_, Option<String>>(2),
            None,
            "{column} has no default"
        );
    }

    let unique = index_definition(&client, "ux_events_user_dice_command_key").await;
    assert!(unique.starts_with("CREATE UNIQUE INDEX"), "{unique}");
    assert!(unique.ends_with("(user_id, dice_command_key)"), "{unique}");

    for (name, column) in PARTIAL_INDEXES {
        let definition = index_definition(&client, name).await;
        assert!(!definition.contains("UNIQUE"), "{definition}");
        assert!(
            definition.ends_with(&format!("({column}) WHERE ({column} IS NOT NULL)")),
            "{definition}"
        );
    }

    // The old expression index stays until every reader has moved.
    index_definition(&client, "ix_events_user_dice_command_key").await;

    // Re-runnable: applying the file again changes nothing and does not fail.
    client.batch_execute(MIGRATION).await.unwrap();

    // The unique index rejects a second row with the same owner and key, and
    // rows with no key never conflict.
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (7922, 'event-columns-owner');
             INSERT INTO events (type, timestamp, user_id, dice_command_key)
             VALUES ('reset_dice', NOW(), 7922, NULL), ('reset_dice', NOW(), 7922, NULL),
                    ('reset_dice', NOW(), 7922, 'key-1');",
        )
        .await
        .unwrap();
    let duplicate = client
        .execute(
            "INSERT INTO events (type, timestamp, user_id, dice_command_key)
             VALUES ('reset_dice', NOW(), 7922, 'key-1')",
            &[],
        )
        .await
        .expect_err("a second row with the same dice key must fail");
    assert_eq!(
        duplicate.code(),
        Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION)
    );

    drop(client);
    db.drop_database().await;
}
