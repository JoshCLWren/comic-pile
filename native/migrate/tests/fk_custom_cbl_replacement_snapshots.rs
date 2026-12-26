#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598: custom_cbl_replacement_snapshots carry real foreign keys. The
//! snapshot is an owned row, so deleting its owner list or source list
//! cascades to the snapshot.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{error::SqlState, Client};

const MIGRATION: &str =
    include_str!("../migrations/U1798264010__fk_custom_cbl_replacement_snapshots.sql");

async fn seed(client: &Client) {
    client
        .batch_execute(
            "CREATE TABLE public.users (id integer PRIMARY KEY);
             CREATE TABLE public.custom_cbl_lists (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));
             CREATE TABLE public.cbl_source_lists (id integer PRIMARY KEY);
             CREATE TABLE public.custom_cbl_replacement_snapshots (
                 id integer PRIMARY KEY,
                 user_id integer NOT NULL,
                 list_id integer NOT NULL,
                 source_list_id integer NOT NULL,
                 source_revision_sha varchar(64) NOT NULL,
                 source_content_hash varchar(64) NOT NULL,
                 list_version_before integer NOT NULL,
                 list_version_after integer NOT NULL,
                 before_state_json jsonb NOT NULL,
                 after_state_json jsonb NOT NULL,
                 created_at timestamp with time zone NOT NULL
             );
             COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.list_id IS 'legacy: #7598';
             COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.source_list_id IS 'legacy: #7598';
             COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.user_id IS 'legacy: #7598';
             INSERT INTO public.users VALUES (1);
             INSERT INTO public.custom_cbl_lists VALUES (10, 1);
             INSERT INTO public.cbl_source_lists VALUES (20);
             INSERT INTO public.custom_cbl_replacement_snapshots (id, user_id, list_id, source_list_id,
                 source_revision_sha, source_content_hash, list_version_before, list_version_after,
                 before_state_json, after_state_json, created_at)
             VALUES (1, 1, 10, 20, 'sha', 'hash', 1, 2, '{}'::jsonb, '{}'::jsonb, NOW());",
        )
        .await
        .unwrap();
}

async fn rows(client: &Client) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM public.custom_cbl_replacement_snapshots",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn owned_references_cascade_with_comments_cleared() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(rows(&client).await, 1);
    // Three validated CASCADE foreign keys, each with a leading index.
    let fks: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint c
              WHERE c.conrelid = 'public.custom_cbl_replacement_snapshots'::regclass
                AND c.conname IN (
                    'custom_cbl_replacement_snapshots_list_id_fkey',
                    'custom_cbl_replacement_snapshots_source_list_id_fkey',
                    'custom_cbl_replacement_snapshots_user_id_fkey')
                AND c.convalidated AND c.confdeltype = 'c'
                AND EXISTS (SELECT 1 FROM pg_index i
                             WHERE i.indrelid = c.conrelid AND i.indisvalid
                               AND i.indkey[0] = c.conkey[1])",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(fks, 3);
    let comments: Vec<Option<String>> = client
        .query(
            "SELECT col_description(a.attrelid, a.attnum)
          FROM pg_attribute a WHERE a.attrelid = 'public.custom_cbl_replacement_snapshots'::regclass
            AND a.attname IN ('list_id', 'source_list_id', 'user_id') ORDER BY a.attname",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(comments, vec![None, None, None]);

    // A dangling reference is rejected.
    let err = client
        .batch_execute(
            "INSERT INTO public.custom_cbl_replacement_snapshots (id, user_id, list_id, source_list_id,
                source_revision_sha, source_content_hash, list_version_before, list_version_after,
                before_state_json, after_state_json, created_at)
             VALUES (2, 1, 99, 20, 'sha', 'hash', 1, 2, '{}'::jsonb, '{}'::jsonb, NOW())",
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));

    // Deleting the owner list cascades to the snapshot.
    client
        .batch_execute("DELETE FROM public.custom_cbl_lists WHERE id = 10")
        .await
        .unwrap();
    assert_eq!(
        rows(&client).await,
        0,
        "owned snapshot cascades with its list"
    );
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn existing_orphans_report_the_count_without_erasing_rows() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    client
        .batch_execute(
            "INSERT INTO public.custom_cbl_replacement_snapshots (id, user_id, list_id, source_list_id,
                source_revision_sha, source_content_hash, list_version_before, list_version_after,
                before_state_json, after_state_json, created_at)
             VALUES (2, 1, 99, 20, 'sha', 'hash', 1, 2, '{}'::jsonb, '{}'::jsonb, NOW())",
        )
        .await
        .unwrap();
    let before = rows(&client).await;

    let tx = client.transaction().await.unwrap();
    let err = tx.batch_execute(MIGRATION).await.unwrap_err();
    assert!(err
        .as_db_error()
        .unwrap()
        .message()
        .contains("1 list_id, 0 source_list_id, 0 user_id; no rows changed"));
    tx.rollback().await.unwrap();

    assert_eq!(
        rows(&client).await,
        before,
        "no rows changed on failed migration"
    );
    let installed: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint
              WHERE conrelid = 'public.custom_cbl_replacement_snapshots'::regclass
                AND conname = 'custom_cbl_replacement_snapshots_list_id_fkey'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(installed, 0);
    drop(client);
    db.drop_database().await;
}
