#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Exercise the real legacy table and migration on disposable PostgreSQL.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::Client;

const LEGACY: &str = include_str!("../migrations/V22__roll_tag_filters.sql");
const MIGRATION: &str = include_str!("../migrations/U1797996002__roll_tag_filter_tags.sql");
const SEED: &str = "CREATE TABLE public.users (id integer PRIMARY KEY);
    CREATE TABLE public.tags (id integer PRIMARY KEY);
    INSERT INTO public.users VALUES (1), (2);
    INSERT INTO public.tags VALUES (10), (20), (30);";

async fn memberships(client: &Client) -> Vec<(i32, i32, String)> {
    client
        .query(
            "SELECT user_id, tag_id, mode FROM public.roll_tag_filter_tags ORDER BY 1,2,3",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect()
}

#[tokio::test]
async fn backfill_and_legacy_writes_preserve_each_membership() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    client.batch_execute(SEED).await.unwrap();
    client.batch_execute(LEGACY).await.unwrap();
    client
        .batch_execute(
            "INSERT INTO public.roll_tag_filters (user_id, include_tag_ids, exclude_tag_ids)
        VALUES (1, '{10,10,20}', '{20,30}')",
        )
        .await
        .unwrap();
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();
    let indexed_fks: i64 = client.query_one(
        "SELECT count(*) FROM pg_constraint c WHERE c.conrelid = 'public.roll_tag_filter_tags'::regclass
          AND c.contype = 'f' AND EXISTS (SELECT 1 FROM pg_index i
          WHERE i.indrelid = c.conrelid AND i.indisvalid AND i.indkey[0] = c.conkey[1])", &[]).await.unwrap().get(0);
    assert_eq!(indexed_fks, 2);
    let bad_mode = client
        .batch_execute("INSERT INTO public.roll_tag_filter_tags VALUES (1,10,'any')")
        .await
        .unwrap_err();
    assert_eq!(
        bad_mode.code(),
        Some(&tokio_postgres::error::SqlState::CHECK_VIOLATION)
    );
    assert_eq!(
        memberships(&client).await,
        [
            (1, 10, "include".into()),
            (1, 20, "exclude".into()),
            (1, 20, "include".into()),
            (1, 30, "exclude".into())
        ]
    );
    client.batch_execute("INSERT INTO public.roll_tag_filters (user_id, exclude_tag_ids) VALUES (2, '{10}');
        UPDATE public.roll_tag_filters SET include_tag_ids = '{30,30}', exclude_tag_ids = '{}' WHERE user_id = 1;
        UPDATE public.roll_tag_filters SET include_mode = 'all' WHERE user_id = 1;").await.unwrap();
    assert_eq!(
        memberships(&client).await,
        [(1, 30, "include".into()), (2, 10, "exclude".into())]
    );
    let invalid = client
        .batch_execute(
            "UPDATE public.roll_tag_filters SET include_tag_ids = '{99}' WHERE user_id = 1",
        )
        .await
        .unwrap_err();
    assert_eq!(
        invalid.code(),
        Some(&tokio_postgres::error::SqlState::FOREIGN_KEY_VIOLATION)
    );
    assert_eq!(
        memberships(&client).await,
        [(1, 30, "include".into()), (2, 10, "exclude".into())]
    );
    client
        .batch_execute("DELETE FROM public.tags WHERE id = 30")
        .await
        .unwrap();
    assert_eq!(memberships(&client).await, [(2, 10, "exclude".into())]);
    let rollback: Vec<i32> = client
        .query_one(
            "SELECT include_tag_ids FROM public.roll_tag_filters WHERE user_id = 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(rollback, vec![30, 30]);
    client
        .batch_execute("DELETE FROM public.roll_tag_filters WHERE user_id = 2")
        .await
        .unwrap();
    assert!(memberships(&client).await.is_empty());
    client
        .batch_execute(
            "INSERT INTO public.roll_tag_filters (user_id, include_tag_ids) VALUES (2, '{20}');
        DELETE FROM public.users WHERE id = 2",
        )
        .await
        .unwrap();
    assert!(memberships(&client).await.is_empty());
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn missing_and_null_tags_abort_before_copying() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    client.batch_execute(SEED).await.unwrap();
    client.batch_execute(LEGACY).await.unwrap();
    for invalid in [Some(99_i32), None] {
        client
            .execute(
                "INSERT INTO public.roll_tag_filters (user_id, include_tag_ids, exclude_tag_ids)
            VALUES (1,'{10}',ARRAY[$1::integer])",
                &[&invalid],
            )
            .await
            .unwrap();
        let tx = client.transaction().await.unwrap();
        let err = tx.batch_execute(MIGRATION).await.unwrap_err();
        tx.rollback().await.unwrap();
        assert!(err
            .as_db_error()
            .unwrap()
            .message()
            .contains("missing or unmappable tag id"));
        let no_join: bool = client
            .query_one(
                "SELECT to_regclass('public.roll_tag_filter_tags') IS NULL",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert!(no_join);
        client
            .batch_execute("DELETE FROM public.roll_tag_filters")
            .await
            .unwrap();
    }
    drop(client);
    db.drop_database().await;
}
