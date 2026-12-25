#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598 local-target foreign keys. The original exact-one shape and untouched
//! provider-volume and origin provenance behavior are part of this regression.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{error::SqlState, Client};

const BASELINE: &str = include_str!("../migrations/V1__baseline.sql");
const ORIGIN: &str =
    include_str!("../migrations/U1797215416__collection_exclusion_origin_thread.sql");
const MIGRATION: &str =
    include_str!("../migrations/U1798054899__fk_collection_exclusions_targets.sql");

async fn seed(client: &Client) {
    client.batch_execute("CREATE TABLE public.users (id integer PRIMARY KEY);
        CREATE TABLE public.threads (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));
        CREATE TABLE public.issues (id integer PRIMARY KEY, thread_id integer NOT NULL REFERENCES public.threads(id) ON DELETE CASCADE);
        INSERT INTO public.users VALUES (1), (2);
        INSERT INTO public.threads VALUES (10,1),(20,2);
        INSERT INTO public.issues VALUES (11,10),(21,20);").await.unwrap();
    // Run the real baseline table definition (including its shape and positive
    // id checks), without applying unrelated full-history catalog migrations.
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
        VALUES (1,1,10,NULL,NULL,NULL,NULL,NOW()), (2,1,NULL,11,NULL,NULL,NULL,NOW()),
        (3,1,NULL,NULL,'comicvine','4050-123',10,NOW()),
        (4,2,20,NULL,NULL,NULL,NULL,NOW()), (5,2,NULL,21,NULL,NULL,NULL,NOW()),
        (6,2,NULL,NULL,'comicvine','4050-456',NULL,NOW());").await.unwrap();
}

async fn ids(client: &Client) -> Vec<i32> {
    client
        .query(
            "SELECT id FROM public.collection_exclusions ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect()
}

#[tokio::test]
async fn local_targets_cascade_without_changing_volume_exclusions() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(ids(&client).await, [1, 2, 3, 4, 5, 6]);
    let indexed: i64 = client.query_one("SELECT count(*) FROM pg_constraint c
          WHERE c.conrelid='public.collection_exclusions'::regclass
           AND c.conname IN ('collection_exclusions_thread_id_fkey','collection_exclusions_issue_id_fkey')
           AND c.convalidated AND c.confdeltype='c'
           AND EXISTS (SELECT 1 FROM pg_index i WHERE i.indrelid=c.conrelid AND i.indisvalid AND i.indkey[0]=c.conkey[1])", &[]).await.unwrap().get(0);
    assert_eq!(indexed, 2);
    let comments: Vec<Option<String>> = client
        .query(
            "SELECT col_description(a.attrelid,a.attnum)
        FROM pg_attribute a WHERE a.attrelid='public.collection_exclusions'::regclass
          AND a.attname IN ('issue_id','thread_id','origin_thread_id') ORDER BY a.attname",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(comments, vec![None, Some("legacy: #7598".into()), None]);
    for target in ["thread_id", "issue_id"] {
        let err = client.batch_execute(&format!("INSERT INTO public.collection_exclusions(id,user_id,{target},created_at) VALUES (7,1,99,NOW())")).await.unwrap_err();
        assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));
    }
    let err = client.batch_execute("INSERT INTO public.collection_exclusions(id,user_id,thread_id,issue_id,created_at) VALUES (7,1,10,11,NOW())").await.unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::CHECK_VIOLATION));
    client
        .batch_execute("DELETE FROM public.issues WHERE id=11")
        .await
        .unwrap();
    assert_eq!(ids(&client).await, [1, 3, 4, 5, 6]);
    client
        .batch_execute("DELETE FROM public.threads WHERE id=10")
        .await
        .unwrap();
    assert_eq!(ids(&client).await, [3, 4, 5, 6]);
    let origin: i32 = client
        .query_one(
            "SELECT origin_thread_id FROM public.collection_exclusions WHERE id=3",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        origin, 10,
        "preserve stop-created volume provenance rather than marking it preexisting"
    );
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn existing_missing_targets_report_exact_counts_without_erasing_rows() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    client
        .batch_execute(
            "INSERT INTO public.collection_exclusions(id,user_id,thread_id,issue_id,created_at)
        VALUES (7,1,99,NULL,NOW()), (8,1,NULL,98,NOW()), (9,1,NULL,97,NOW())",
        )
        .await
        .unwrap();
    let before = ids(&client).await;
    let tx = client.transaction().await.unwrap();
    let err = tx.batch_execute(MIGRATION).await.unwrap_err();
    assert!(err
        .as_db_error()
        .unwrap()
        .message()
        .contains("1 thread_id, 2 issue_id; no rows changed"));
    tx.rollback().await.unwrap();
    assert_eq!(ids(&client).await, before);
    let installed: i64=client.query_one("SELECT count(*) FROM pg_constraint
        WHERE conrelid='public.collection_exclusions'::regclass
          AND conname IN ('collection_exclusions_thread_id_fkey','collection_exclusions_issue_id_fkey')", &[]).await.unwrap().get(0);
    assert_eq!(installed, 0);
    drop(client);
    db.drop_database().await;
}
