#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Exercise the real #7912 migration with PostgreSQL, not a SQL string match.
#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use tokio_postgres::error::SqlState;

const MIGRATION: &str = include_str!("../migrations/U1798045171__threads_status_check.sql");

#[tokio::test]
async fn restricts_new_and_existing_threads_to_the_three_lifecycle_states() {
    let db = receipt_scratch::Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(
        "CREATE TABLE public.threads (id integer PRIMARY KEY, status varchar(20) NOT NULL);
         INSERT INTO public.threads VALUES (1,'active'), (2,'completed'), (3,'excluded'), (4,'typo');"
    ).await.unwrap();

    // The migration refuses incompatible historical data instead of rewriting it.
    let err = client.batch_execute(MIGRATION).await.unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::CHECK_VIOLATION));
    client
        .batch_execute("DELETE FROM public.threads WHERE id = 4")
        .await
        .unwrap();
    client.batch_execute(MIGRATION).await.unwrap();
    for status in ["active", "completed", "excluded"] {
        assert_eq!(
            client
                .execute(
                    "UPDATE public.threads SET status = $1 WHERE id = 1",
                    &[&status]
                )
                .await
                .unwrap(),
            1
        );
    }
    for sql in [
        "INSERT INTO public.threads VALUES (4, 'typo')",
        "UPDATE public.threads SET status = 'typo' WHERE id = 1",
    ] {
        let err = client.batch_execute(sql).await.unwrap_err();
        assert_eq!(err.code(), Some(&SqlState::CHECK_VIOLATION));
        assert_eq!(
            err.as_db_error().unwrap().constraint(),
            Some("ck_threads_status")
        );
    }
    drop(client);
    db.drop_database().await;
}
