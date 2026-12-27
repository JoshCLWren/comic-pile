#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Execute the exact #7914 migration on an isolated local database.
#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::error::SqlState;

const MIGRATION: &str =
    include_str!("../migrations/U1798000006__snapshots_snapshot_kind_notnull.sql");

#[tokio::test]
async fn accepts_owned_delta_and_rejects_unknown_kind_and_missing_owner() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client
        .batch_execute(
            "CREATE TABLE public.users (id integer PRIMARY KEY);
        INSERT INTO public.users VALUES (1);
        CREATE TABLE public.snapshots (
            id integer PRIMARY KEY, user_id integer REFERENCES public.users(id),
            snapshot_kind varchar(20));
        INSERT INTO public.snapshots VALUES (1, 1, 'delta');",
        )
        .await
        .unwrap();
    client.batch_execute(MIGRATION).await.unwrap();
    for kind in ["unknown", "session_start", "legacy_full"] {
        let err = client
            .execute("INSERT INTO public.snapshots VALUES (2, 1, $1)", &[&kind])
            .await
            .unwrap_err();
        assert_eq!(err.code(), Some(&SqlState::CHECK_VIOLATION));
    }
    let err = client
        .batch_execute("INSERT INTO public.snapshots (id, snapshot_kind) VALUES (2, 'delta')")
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::NOT_NULL_VIOLATION));
    client
        .batch_execute("INSERT INTO public.snapshots VALUES (2, 1, 'delta')")
        .await
        .unwrap();
    let count: i64 = client
        .query_one("SELECT count(*) FROM public.snapshots", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        count, 2,
        "existing and new valid owned delta evidence survive"
    );
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn invalid_history_fails_without_rewriting_evidence() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    client
        .batch_execute(
            "CREATE TABLE public.snapshots (id integer PRIMARY KEY,
        user_id integer, snapshot_kind varchar(20));
        INSERT INTO public.snapshots VALUES (1, 1, 'unknown');",
        )
        .await
        .unwrap();
    let tx = client.transaction().await.unwrap();
    let err = tx.batch_execute(MIGRATION).await.unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::CHECK_VIOLATION));
    tx.rollback().await.unwrap();
    let kind: String = client
        .query_one("SELECT snapshot_kind FROM public.snapshots WHERE id=1", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(kind, "unknown");
    client
        .batch_execute("UPDATE public.snapshots SET snapshot_kind='delta', user_id=NULL WHERE id=1")
        .await
        .unwrap();
    let tx = client.transaction().await.unwrap();
    let err = tx.batch_execute(MIGRATION).await.unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::NOT_NULL_VIOLATION));
    tx.rollback().await.unwrap();
    let owner: Option<i32> = client
        .query_one("SELECT user_id FROM public.snapshots WHERE id=1", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(owner, None);
    drop(client);
    db.drop_database().await;
}
