#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598 origin_thread_id foreign key. The exclusion row must survive the
//! origin thread's deletion; only the provenance link is dropped.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{error::SqlState, Client};

const BASELINE: &str = include_str!("../migrations/V1__baseline.sql");
const ORIGIN: &str =
    include_str!("../migrations/U1797215416__collection_exclusion_origin_thread.sql");
const TARGETS: &str =
    include_str!("../migrations/U1798054899__fk_collection_exclusions_targets.sql");
const MIGRATION: &str =
    include_str!("../migrations/U1798307133__fk_collection_exclusions_origin_thread.sql");

async fn seed(client: &Client) {
    client.batch_execute("CREATE TABLE public.users (id integer PRIMARY KEY);
        CREATE TABLE public.threads (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));
        CREATE TABLE public.issues (id integer PRIMARY KEY, thread_id integer NOT NULL REFERENCES public.threads(id) ON DELETE CASCADE);
        INSERT INTO public.users VALUES (1), (2);
        INSERT INTO public.threads VALUES (10,1),(20,2);
        INSERT INTO public.issues VALUES (11,10),(21,20);").await.unwrap();
    let body = BASELINE
        .split_once("CREATE TABLE public.collection_exclusions (")
        .unwrap()
        .1
        .split_once("\n);")
        .unwrap()
        .0;
    client.batch_execute(&format!("CREATE TABLE public.collection_exclusions ({body}\n);
        ALTER TABLE public.collection_exclusions ADD PRIMARY KEY (id);
        ALTER TABLE public.collection_exclusions ADD FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;")).await.unwrap();
    client.batch_execute(ORIGIN).await.unwrap();
    client.batch_execute("COMMENT ON COLUMN public.collection_exclusions.thread_id IS 'legacy: #7598';
        COMMENT ON COLUMN public.collection_exclusions.issue_id IS 'legacy: #7598';
        COMMENT ON COLUMN public.collection_exclusions.origin_thread_id IS 'legacy: #7598';
        INSERT INTO public.collection_exclusions(id,user_id,thread_id,issue_id,provider,external_volume_id,origin_thread_id,created_at)
        VALUES (1,1,10,NULL,NULL,NULL,10,NOW()),
        (2,1,NULL,NULL,'comicvine','4050-123',10,NOW()),
        (3,2,NULL,NULL,'comicvine','4050-456',NULL,NOW());").await.unwrap();
}

#[tokio::test]
async fn origin_thread_fk_sets_null_and_keeps_exclusion() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(TARGETS).await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    let indexed: i64 = client.query_one("SELECT count(*) FROM pg_constraint c
          WHERE c.conrelid='public.collection_exclusions'::regclass
           AND c.conname = 'collection_exclusions_origin_thread_id_fkey'
           AND c.convalidated AND c.confdeltype='n'
           AND EXISTS (SELECT 1 FROM pg_index i WHERE i.indrelid=c.conrelid AND i.indisvalid AND i.indkey[0]=c.conkey[1])", &[]).await.unwrap().get(0);
    assert_eq!(indexed, 1);

    let comment: Option<String> = client
        .query_one(
            "SELECT col_description(a.attrelid,a.attnum)
             FROM pg_attribute a WHERE a.attrelid='public.collection_exclusions'::regclass
               AND a.attname = 'origin_thread_id'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(comment, None);

    let err = client
        .execute(
            "INSERT INTO public.collection_exclusions(id,user_id,provider,external_volume_id,origin_thread_id,created_at)
             VALUES (99,1,'comicvine','4050-x',999,NOW())",
            &[],
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));

    // Deleting the origin thread must keep the volume exclusion but drop the
    // dangling provenance link (SET NULL). The thread-target exclusion (id=1)
    // is removed by the thread_id FK cascade from the earlier targets migration.
    client
        .batch_execute("DELETE FROM public.threads WHERE id=10")
        .await
        .unwrap();
    let rows: Vec<(i32, Option<i32>)> = client
        .query(
            "SELECT id, origin_thread_id FROM public.collection_exclusions ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(rows, vec![(2, None), (3, None)]);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn existing_orphan_origin_thread_is_nullled_and_migration_succeeds() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    // No FK yet, so a dangling origin_thread_id is accepted.
    client
        .batch_execute(
            "INSERT INTO public.collection_exclusions(id,user_id,provider,external_volume_id,origin_thread_id,created_at)
             VALUES (4,1,'comicvine','4050-789',999,NOW())",
        )
        .await
        .unwrap();
    let before: i64 = client
        .query_one("SELECT count(*) FROM public.collection_exclusions", &[])
        .await
        .unwrap()
        .get(0);

    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    // The orphan link is nulled and the exclusion row is kept.
    let origin_thread_id: Option<i32> = client
        .query_one(
            "SELECT origin_thread_id FROM public.collection_exclusions WHERE id = 4",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(origin_thread_id, None);

    let after: i64 = client
        .query_one("SELECT count(*) FROM public.collection_exclusions", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(after, before, "exclusion row kept, link nulled");

    let installed: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint
              WHERE conrelid = 'public.collection_exclusions'::regclass
                AND conname = 'collection_exclusions_origin_thread_id_fkey'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(installed, 1, "FK installed after migration");

    drop(client);
    db.drop_database().await;
}
