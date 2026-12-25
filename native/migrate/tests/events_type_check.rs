#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Exercise the real #7909 migration with PostgreSQL, not a SQL string match.
#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use tokio_postgres::error::SqlState;

const MIGRATION: &str = include_str!("../migrations/U1798095792__events_type_check.sql");

/// Every type production stores plus the two that only current code writes.
const ALLOWED: [&str; 21] = [
    "roll",
    "rate",
    "snooze",
    "unsnooze",
    "manual_die",
    "reset_dice",
    "dismiss",
    "undo",
    "rolled_but_skipped",
    "unskip",
    "shuffle",
    "reorder",
    "delete",
    "issue_read",
    "issue_unread",
    "issue_command",
    "issue_deleted",
    "issues_created",
    "session_mode",
    "reading_mode",
    "reading_graph_repair",
];

#[tokio::test]
async fn accepts_every_known_event_type_and_rejects_others() {
    let db = receipt_scratch::Scratch::create().await;
    let client = db.client().await;
    client
        .batch_execute(
            "CREATE TABLE public.events (id serial PRIMARY KEY, type varchar(50) NOT NULL);
             INSERT INTO public.events (type) VALUES ('roll'), ('typo');",
        )
        .await
        .unwrap();

    // The migration refuses incompatible historical data instead of rewriting it.
    let err = client.batch_execute(MIGRATION).await.unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::CHECK_VIOLATION));
    client
        .batch_execute("DELETE FROM public.events WHERE type = 'typo'")
        .await
        .unwrap();
    client.batch_execute(MIGRATION).await.unwrap();

    for event_type in ALLOWED {
        client
            .execute(
                "INSERT INTO public.events (type) VALUES ($1)",
                &[&event_type],
            )
            .await
            .unwrap_or_else(|e| panic!("{event_type}: {e}"));
    }
    for sql in [
        "INSERT INTO public.events (type) VALUES ('typo')",
        "INSERT INTO public.events (type) VALUES ('ROLL')",
        "UPDATE public.events SET type = 'typo' WHERE type = 'roll'",
    ] {
        let err = client.batch_execute(sql).await.unwrap_err();
        assert_eq!(err.code(), Some(&SqlState::CHECK_VIOLATION));
        assert_eq!(
            err.as_db_error().unwrap().constraint(),
            Some("ck_events_type")
        );
    }
    drop(client);
    db.drop_database().await;
}
