#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598: reader_history_records link columns get real FKs (ON DELETE SET NULL).
//! The audit row must survive subject deletion; only the link is nulled.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{error::SqlState, Client};

const MIGRATION: &str =
    include_str!("../migrations/U1798307134__fk_reader_history_records_links.sql");

async fn seed(client: &Client) {
    client
        .batch_execute(
            "CREATE TABLE public.users (id integer PRIMARY KEY);
             CREATE TABLE public.threads (id integer PRIMARY KEY);
             CREATE TABLE public.issues (id integer PRIMARY KEY);
             CREATE TABLE public.reader_history_records (
                 id bigserial PRIMARY KEY,
                 source_table text NOT NULL,
                 source_id bigint NOT NULL,
                 operation text NOT NULL,
                 reason text NOT NULL,
                 user_id integer,
                 thread_id integer,
                 issue_id integer,
                 issue_number character varying(50),
                 event_type character varying(50),
                 rating double precision,
                 occurred_at timestamp with time zone,
                 row_data jsonb NOT NULL,
                 recorded_at timestamp with time zone NOT NULL DEFAULT now()
             );
             CREATE FUNCTION public.reader_history_records_immutable()
             RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN
                 IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
                     RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
                 END IF;
                 RAISE EXCEPTION 'reader_history_records is append-only' USING ERRCODE = 'restrict_violation';
             END;
             $$;
             CREATE TRIGGER tr_reader_history_records_immutable
             BEFORE UPDATE OR DELETE ON public.reader_history_records
             FOR EACH ROW EXECUTE FUNCTION public.reader_history_records_immutable();
             COMMENT ON COLUMN public.reader_history_records.user_id IS 'legacy: #7598';
             COMMENT ON COLUMN public.reader_history_records.thread_id IS 'legacy: #7598';
             COMMENT ON COLUMN public.reader_history_records.issue_id IS 'legacy: #7598';
             COMMENT ON COLUMN public.reader_history_records.source_id IS 'legacy: #7598';
             INSERT INTO public.users VALUES (1);
             INSERT INTO public.threads VALUES (10);
             INSERT INTO public.issues VALUES (100);
             INSERT INTO public.reader_history_records
                 (source_table, source_id, operation, reason, user_id, thread_id, issue_id, row_data)
             VALUES ('events', 1, 'delete', 'event_deleted', 1, 10, 100, '{\"x\":1}'::jsonb);",
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn link_fks_set_null_and_preserve_rows() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    let fks: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint c
              WHERE c.conrelid = 'public.reader_history_records'::regclass
                AND c.conname IN (
                    'reader_history_records_user_id_fkey',
                    'reader_history_records_thread_id_fkey',
                    'reader_history_records_issue_id_fkey'
                )
                AND c.convalidated AND c.confdeltype = 'n'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(fks, 3);

    for col in ["user_id", "thread_id", "issue_id"] {
        let comment: Option<String> = client
            .query_one(
                "SELECT col_description(a.attrelid, a.attnum) FROM pg_attribute a
                  WHERE a.attrelid = 'public.reader_history_records'::regclass
                    AND a.attname = $1",
                &[&col],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(comment, None, "{col} legacy comment should be removed");
    }
    let source_comment: Option<String> = client
        .query_one(
            "SELECT col_description(a.attrelid, a.attnum) FROM pg_attribute a
              WHERE a.attrelid = 'public.reader_history_records'::regclass
                AND a.attname = 'source_id'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        source_comment.as_deref(),
        Some("legacy: #7598"),
        "polymorphic source_id remains tracked separately"
    );

    // direct tampering is still blocked
    let err = client
        .execute(
            "UPDATE public.reader_history_records SET reason = 'tampered'",
            &[],
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::RESTRICT_VIOLATION));

    // deleting subjects nulls links but preserves the audit row
    client
        .batch_execute("DELETE FROM public.issues WHERE id = 100")
        .await
        .unwrap();
    client
        .batch_execute("DELETE FROM public.threads WHERE id = 10")
        .await
        .unwrap();
    client
        .batch_execute("DELETE FROM public.users WHERE id = 1")
        .await
        .unwrap();

    let row = client
        .query_one(
            "SELECT user_id, thread_id, issue_id, reason, source_table, source_id
             FROM public.reader_history_records",
            &[],
        )
        .await
        .unwrap();
    let user_id: Option<i32> = row.get(0);
    let thread_id: Option<i32> = row.get(1);
    let issue_id: Option<i32> = row.get(2);
    let reason: String = row.get(3);
    let source_table: String = row.get(4);
    let source_id: i64 = row.get(5);
    assert_eq!(user_id, None);
    assert_eq!(thread_id, None);
    assert_eq!(issue_id, None);
    assert_eq!(reason, "event_deleted");
    assert_eq!(source_table, "events");
    assert_eq!(source_id, 1);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn orphan_links_are_nullled_and_migration_succeeds() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    // No FK yet, so a dangling user_id is accepted.
    client
        .batch_execute(
            "INSERT INTO public.reader_history_records
                (source_table, source_id, operation, reason, user_id, thread_id, issue_id, row_data)
             VALUES ('events', 2, 'delete', 'event_deleted', 999, 10, 100, '{}'::jsonb)",
        )
        .await
        .unwrap();
    let before: i64 = client
        .query_one("SELECT count(*) FROM public.reader_history_records", &[])
        .await
        .unwrap()
        .get(0);

    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    // The orphan link is nulled and the audit row is kept.
    let user_id: Option<i32> = client
        .query_one(
            "SELECT user_id FROM public.reader_history_records WHERE source_id = 2",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(user_id, None);

    let after: i64 = client
        .query_one("SELECT count(*) FROM public.reader_history_records", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(after, before, "audit row kept, link nulled");

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn direct_link_nulling_matches_recorded_contract() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    // Direct link-column nulling is permitted by the trigger: ON DELETE SET NULL
    // foreign keys perform exactly such updates when a subject is deleted, and
    // the trigger cannot tell them apart from ordinary DML. This is the recorded
    // contract (see the migration comment); production protection comes from the
    // revoked journal write privileges, not from the trigger alone.
    let result = client
        .execute(
            "UPDATE public.reader_history_records SET thread_id = NULL WHERE id = 1",
            &[],
        )
        .await;
    assert!(
        result.is_ok(),
        "direct link-column nulling must not be rejected: {result:?}"
    );

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn links_to_removed_subjects_become_null() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    client
        .batch_execute(
            "INSERT INTO public.reader_history_records
                (source_table, source_id, operation, reason, user_id, thread_id, issue_id, row_data)
             VALUES ('threads', 11, 'delete', 'thread_deleted', 1, 11, NULL, '{\"id\":11}'::jsonb),
                    ('issues', 101, 'delete', 'issue_deleted', 1, 10, 101, '{\"id\":101}'::jsonb)",
        )
        .await
        .unwrap();

    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    let rows: Vec<(i64, Option<i32>, Option<i32>)> = client
        .query(
            "SELECT source_id, thread_id, issue_id
             FROM public.reader_history_records ORDER BY source_id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        rows,
        vec![
            (1, Some(10), Some(100)),
            (11, None, None),
            (101, Some(10), None),
        ]
    );

    // the maintenance setting does not outlive the backfill
    let err = client
        .execute(
            "UPDATE public.reader_history_records SET reason = 'tampered'",
            &[],
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::RESTRICT_VIOLATION));

    drop(client);
    db.drop_database().await;
}
