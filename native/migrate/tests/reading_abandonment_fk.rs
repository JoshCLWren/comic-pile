#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598 reading abandonment foreign keys. Operations, targets and entries
/// name owned ids; deleting the subject cascades so an abandonment whose list,
//! anchor issue, target thread/issue or entry is gone is removed with it.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{error::SqlState, Client};

const MIGRATION: &str = include_str!("../migrations/U1798127262__fk_reading_abandonment.sql");

async fn seed(client: &Client) {
    client
        .batch_execute(
            "CREATE TABLE public.users (id integer PRIMARY KEY);
        CREATE TABLE public.threads (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));
        CREATE TABLE public.issues (id integer PRIMARY KEY, thread_id integer NOT NULL REFERENCES public.threads(id));
        CREATE TABLE public.custom_cbl_lists (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));
        CREATE TABLE public.custom_cbl_entries (id integer PRIMARY KEY);
        CREATE TABLE public.queue_exclusion_groups (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));
        CREATE TABLE public.collection_exclusions (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));

        CREATE TABLE public.reading_abandonment_operations (
            id integer PRIMARY KEY,
            user_id integer NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
            list_id integer NOT NULL,
            mode character varying(16) NOT NULL,
            anchor_issue_id integer,
            status character varying(16) NOT NULL DEFAULT 'committed',
            scope_hash character varying(64) NOT NULL,
            queue_exclusion_group_id integer REFERENCES public.queue_exclusion_groups(id) ON DELETE SET NULL,
            preview json NOT NULL DEFAULT '{}'::json,
            created_at timestamp with time zone NOT NULL DEFAULT now()
        );

        CREATE TABLE public.reading_abandonment_targets (
            id integer PRIMARY KEY,
            operation_id integer NOT NULL REFERENCES public.reading_abandonment_operations(id) ON DELETE CASCADE,
            thread_id integer NOT NULL,
            issue_id integer,
            scope character varying(8) NOT NULL,
            collection_exclusion_id integer REFERENCES public.collection_exclusions(id) ON DELETE SET NULL,
            was_active_queue boolean NOT NULL DEFAULT false
        );

        CREATE TABLE public.reading_abandonment_entries (
            id integer PRIMARY KEY,
            operation_id integer NOT NULL REFERENCES public.reading_abandonment_operations(id) ON DELETE CASCADE,
            entry_id integer NOT NULL,
            previous_skipped boolean NOT NULL DEFAULT false
        );

        INSERT INTO public.users VALUES (1), (2);
        INSERT INTO public.threads VALUES (10,1),(20,2);
        INSERT INTO public.issues VALUES (11,10),(21,20),(31,10);
        INSERT INTO public.custom_cbl_lists VALUES (1,1),(2,2);
        INSERT INTO public.custom_cbl_entries VALUES (100),(101);
        INSERT INTO public.queue_exclusion_groups VALUES (5,1);
        INSERT INTO public.collection_exclusions VALUES (6,1);

        INSERT INTO public.reading_abandonment_operations
            (id,user_id,list_id,mode,anchor_issue_id,scope_hash,queue_exclusion_group_id)
        VALUES (1,1,1,'branch','op1-hash','11',5),
               (2,2,2,'whole_list','op2-hash',NULL,NULL);

        INSERT INTO public.reading_abandonment_targets
            (id,operation_id,thread_id,issue_id,scope,collection_exclusion_id)
        VALUES (1,1,10,11,'issue',6),
               (2,1,20,NULL,'series',NULL),
               (3,2,10,NULL,'series',NULL);

        INSERT INTO public.reading_abandonment_entries (id,operation_id,entry_id,previous_skipped)
        VALUES (1,1,100,false),(2,2,101,true);

        COMMENT ON COLUMN public.reading_abandonment_operations.list_id IS 'legacy: #7598';
        COMMENT ON COLUMN public.reading_abandonment_operations.anchor_issue_id IS 'legacy: #7598';
        COMMENT ON COLUMN public.reading_abandonment_targets.thread_id IS 'legacy: #7598';
        COMMENT ON COLUMN public.reading_abandonment_targets.issue_id IS 'legacy: #7598';
        COMMENT ON COLUMN public.reading_abandonment_entries.entry_id IS 'legacy: #7598';
        ",
        )
        .await
        .unwrap();
}

async fn op_ids(client: &Client) -> Vec<i32> {
    client
        .query("SELECT id FROM public.reading_abandonment_operations ORDER BY id", &[])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect()
}

async fn target_ids(client: &Client) -> Vec<i32> {
    client
        .query("SELECT id FROM public.reading_abandonment_targets ORDER BY id", &[])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect()
}

async fn entry_ids(client: &Client) -> Vec<i32> {
    client
        .query("SELECT id FROM public.reading_abandonment_entries ORDER BY id", &[])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect()
}

#[tokio::test]
async fn owned_abandonment_references_cascade_without_orphaning() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    // Five validated CASCADE FKs, each with a leading-column index.
    let indexed: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint c
          WHERE c.conrelid IN (
              'public.reading_abandonment_operations'::regclass,
              'public.reading_abandonment_targets'::regclass,
              'public.reading_abandonment_entries'::regclass)
           AND c.conname IN (
              'reading_abandonment_operations_list_id_fkey',
              'reading_abandonment_operations_anchor_issue_id_fkey',
              'reading_abandonment_targets_thread_id_fkey',
              'reading_abandonment_targets_issue_id_fkey',
              'reading_abandonment_entries_entry_id_fkey')
           AND c.convalidated AND c.confdeltype='c'
           AND EXISTS (SELECT 1 FROM pg_index i
                       WHERE i.indrelid=c.conrelid AND i.indisvalid
                         AND i.indkey[0]=c.conkey[1])",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(indexed, 5);

    // Legacy exemptions are cleared.
    let comments: Vec<Option<String>> = client
        .query(
            "SELECT col_description(a.attrelid,a.attnum)
        FROM pg_attribute a
        WHERE (a.attrelid,a.attname) IN (
            ('public.reading_abandonment_operations'::regclass,'list_id'),
            ('public.reading_abandonment_operations'::regclass,'anchor_issue_id'),
            ('public.reading_abandonment_targets'::regclass,'thread_id'),
            ('public.reading_abandonment_targets'::regclass,'issue_id'),
            ('public.reading_abandonment_entries'::regclass,'entry_id'))
        ORDER BY a.attrelid::text, a.attname",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(comments, vec![None, None, None, None, None]);

    // Dangling inserts are rejected.
    for (col, bad) in [("list_id", 99), ("anchor_issue_id", 98)] {
        let err = client
            .batch_execute(&format!(
                "INSERT INTO public.reading_abandonment_operations(id,user_id,{col},mode,scope_hash) VALUES (9,2,{bad},'whole_list','bad-hash')"
            ))
            .await
            .unwrap_err();
        assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));
    }
    let err = client
        .batch_execute(
            "INSERT INTO public.reading_abandonment_targets(id,operation_id,thread_id,issue_id,scope) VALUES (9,1,10,97,'issue')",
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));
    let err = client
        .batch_execute(
            "INSERT INTO public.reading_abandonment_entries(id,operation_id,entry_id) VALUES (9,1,96)",
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));

    // Deleting an owned subject cascades: removing anchor issue 11 removes op 1
    // and its targets/entries; removing list 1 removes any op referencing it.
    client
        .batch_execute("DELETE FROM public.issues WHERE id=11")
        .await
        .unwrap();
    assert_eq!(op_ids(&client).await, vec![2]);
    assert_eq!(target_ids(&client).await, vec![3]);
    assert_eq!(entry_ids(&client).await, vec![2]);

    client
        .batch_execute("DELETE FROM public.custom_cbl_lists WHERE id=1")
        .await
        .unwrap();
    assert_eq!(op_ids(&client).await, vec![2]);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn existing_missing_references_report_exact_counts_without_erasing_rows() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    // Dangle op 1's list and anchor, target 1's thread, entry 1's entry.
    client
        .batch_execute(
            "UPDATE public.reading_abandonment_operations SET list_id=99, anchor_issue_id=98 WHERE id=1;
         UPDATE public.reading_abandonment_targets SET thread_id=97 WHERE id=1;
         UPDATE public.reading_abandonment_entries SET entry_id=96 WHERE id=1;",
        )
        .await
        .unwrap();
    let before_ops = op_ids(&client).await;
    let before_targets = target_ids(&client).await;
    let before_entries = entry_ids(&client).await;
    let tx = client.transaction().await.unwrap();
    let err = tx.batch_execute(MIGRATION).await.unwrap_err();
    assert!(err
        .as_db_error()
        .unwrap()
        .message()
        .contains("1 lists, 1 anchor issues, 1 target threads, 0 target issues, 1 entries; no rows changed"));
    tx.rollback().await.unwrap();
    assert_eq!(op_ids(&client).await, before_ops);
    assert_eq!(target_ids(&client).await, before_targets);
    assert_eq!(entry_ids(&client).await, before_entries);
    let installed: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint
        WHERE conrelid IN ('public.reading_abandonment_operations'::regclass,
                           'public.reading_abandonment_targets'::regclass,
                           'public.reading_abandonment_entries'::regclass)
          AND conname IN (
              'reading_abandonment_operations_list_id_fkey',
              'reading_abandonment_operations_anchor_issue_id_fkey',
              'reading_abandonment_targets_thread_id_fkey',
              'reading_abandonment_targets_issue_id_fkey',
              'reading_abandonment_entries_entry_id_fkey')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(installed, 0);
    drop(client);
    db.drop_database().await;
}
