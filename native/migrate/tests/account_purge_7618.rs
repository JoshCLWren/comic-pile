#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7618 DB-backed regression for `U1798260672__account_purge`: purge_account
//! removes one account and its private rows without an archive copy, keeps
//! every other account byte-identical, and leaves the history and snapshot
//! guards closed to everything else.

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

const PURGE: i32 = 1798260672;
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
            "migrate_test_purge_7618_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        Scratch {
            url: with_database(&admin_url(), &name),
            name,
        }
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

fn all_migrations() -> Vec<refinery::Migration> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut entries: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem.split_once("__").unwrap();
            let version: i32 = prefix.get(1..).unwrap().parse().unwrap();
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    entries.sort_by_key(|(version, _, _)| *version);
    entries
        .into_iter()
        .map(|(_, name, sql)| refinery::Migration::unapplied(&name, &sql).unwrap())
        .collect()
}

/// Readers: 7781001 is real, 7781002 is a test account and 7781003 authors a
/// definition that 7781001 adopted. Each reader deletes one event, so the
/// history archive holds one row for 7781001 and one for 7781002.
const SEED: &str = r#"
INSERT INTO users (id, username) VALUES (7781001, 'real-reader'), (7781002, 'test-reader'), (7781003, 'author-reader');
INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status)
VALUES (7782001, 7781001, 'Real', 2, 1, 'active'), (7782002, 7781002, 'Test', 2, 1, 'active'), (7782003, 7781003, 'Author', 1, 1, 'active');
INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
VALUES (7783001, 7782001, '1', 'read', NOW(), 1), (7783002, 7782001, '2', 'unread', NOW(), 2),
       (7783003, 7782002, '1', 'read', NOW(), 1), (7783004, 7782002, '2', 'unread', NOW(), 2),
       (7783005, 7782003, '1', 'unread', NOW(), 1);
INSERT INTO events (id, type, user_id, thread_id, issue_id) VALUES
  (7784001, 'snooze', 7781001, 7782001, 7783001), (7784002, 'snooze', 7781001, 7782001, 7783001),
  (7784003, 'snooze', 7781002, 7782002, 7783003), (7784004, 'snooze', 7781002, 7782002, 7783003);
DELETE FROM events WHERE id IN (7784002, 7784004);
INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at)
VALUES (7785001, 7781002, 'Test list', NOW(), NOW()), (7785003, 7781003, 'Author list', NOW(), NOW()), (7785004, 7781001, 'Adopted', NOW(), NOW());
INSERT INTO global_cbl_definitions (id, definition_key, name, mode, authority_user_id, authority_custom_cbl_list_id)
VALUES (7786001, 'authored:purge-test', 'Test def', 'loose', 7781002, 7785001),
       (7786003, 'authored:purge-author', 'Author def', 'loose', 7781003, 7785003);
INSERT INTO global_cbl_definition_entries (definition_id, position, issue_id, gate)
VALUES (7786001, 1, 7783003, 'none'), (7786003, 1, 7783005, 'none');
INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id)
VALUES (7786001, 7781002, 7785001), (7786003, 7781003, 7785003), (7786003, 7781001, 7785004);
INSERT INTO global_cbl_personal_state_snapshots
    (definition_id, adoption_id, user_id, custom_cbl_list_id, definition_key)
SELECT a.definition_id, a.id, a.user_id, a.custom_cbl_list_id, d.definition_key
FROM global_cbl_definition_adoptions a
JOIN global_cbl_definitions d ON d.id = a.definition_id
WHERE a.definition_id = 7786001;
"#;

/// Every row of the real reader and the shared author, as comparable JSON.
const REAL_ROWS: &str = r#"
    SELECT string_agg(row_json, E'\n' ORDER BY row_json) FROM (
        SELECT row_to_json(u)::text AS row_json FROM public.users u WHERE id IN (7781001, 7781003)
        UNION ALL SELECT row_to_json(t)::text FROM public.threads t WHERE user_id IN (7781001, 7781003)
        UNION ALL SELECT row_to_json(i)::text FROM public.issues i
            WHERE thread_id IN (SELECT id FROM public.threads WHERE user_id IN (7781001, 7781003))
        UNION ALL SELECT row_to_json(e)::text FROM public.events e WHERE user_id IN (7781001, 7781003)
        UNION ALL SELECT row_to_json(r)::text FROM public.reader_history_records r
            WHERE user_id IN (7781001, 7781003)
        UNION ALL SELECT row_to_json(d)::text FROM public.global_cbl_definitions d WHERE id = 7786003
        UNION ALL SELECT row_to_json(a)::text FROM public.global_cbl_definition_adoptions a
            WHERE definition_id = 7786003
    ) rows"#;

async fn migrated_and_seeded() -> (Scratch, Client) {
    let scratch = Scratch::create().await;
    let mut client = scratch.client().await;
    let migrations = all_migrations();
    assert!(migrations
        .iter()
        .any(|migration| migration.version() == PURGE));
    let mut runner = refinery::Runner::new(&migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    client.batch_execute(SEED).await.unwrap();
    (scratch, client)
}

async fn count(client: &Client, sql: &str) -> i64 {
    client.query_one(sql, &[]).await.unwrap().get(0)
}

async fn real_rows(client: &Client) -> String {
    client.query_one(REAL_ROWS, &[]).await.unwrap().get(0)
}

fn sqlstate(error: &tokio_postgres::Error) -> String {
    error
        .code()
        .map(|code| code.code().to_string())
        .unwrap_or_default()
}

#[tokio::test]
async fn purge_removes_account_without_archive_and_keeps_other_rows() {
    let (scratch, client) = migrated_and_seeded().await;
    let before = real_rows(&client).await;
    assert_eq!(
        count(
            &client,
            "SELECT count(*) FROM public.reader_history_records"
        )
        .await,
        2
    );

    let result: String = client
        .query_one(
            "SELECT public.purge_account(7781002, 'generated test account')::text",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let result: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(result["threads_removed"], 1);
    assert_eq!(result["history_rows_removed"], 1);

    for sql in [
        "SELECT count(*) FROM public.users WHERE id = 7781002",
        "SELECT count(*) FROM public.threads WHERE user_id = 7781002",
        "SELECT count(*) FROM public.issues WHERE id IN (7783003, 7783004)",
        "SELECT count(*) FROM public.events WHERE user_id = 7781002",
        "SELECT count(*) FROM public.global_cbl_definitions WHERE id = 7786001",
        "SELECT count(*) FROM public.global_cbl_personal_state_snapshots WHERE user_id = 7781002",
        "SELECT count(*) FROM public.reader_history_records WHERE user_id = 7781002",
        "SELECT count(*) FROM public.reader_history_events_archive WHERE user_id = 7781002",
        "SELECT count(*) FROM public.reader_history_threads WHERE user_id = 7781002",
    ] {
        assert_eq!(count(&client, sql).await, 0, "{sql}");
    }
    assert_eq!(
        count(
            &client,
            "SELECT count(*) FROM public.reader_history_records"
        )
        .await,
        1,
        "the purge writes no archive copy and keeps the real reader's row"
    );
    assert_eq!(
        real_rows(&client).await,
        before,
        "other accounts stay byte-identical"
    );

    let audit = client
        .query_one(
            "SELECT reason, history_rows_removed FROM public.account_purges",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(audit.get::<_, String>(0), "generated test account");
    assert_eq!(audit.get::<_, i32>(1), 1);
    let columns: String = client
        .query_one(
            "SELECT string_agg(column_name::text, ',' ORDER BY ordinal_position)
             FROM information_schema.columns
             WHERE table_schema = 'public' AND table_name = 'account_purges'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        columns, "id,reason,transaction_id,history_rows_removed,purged_at",
        "the audit row keeps no account id"
    );

    // After the purge, the guards are closed again.
    for sql in [
        "DELETE FROM public.reader_history_records",
        "UPDATE public.reader_history_records SET reason = 'changed'",
        "DELETE FROM public.reader_history_events_archive",
    ] {
        let error = client.batch_execute(sql).await.unwrap_err();
        assert_eq!(sqlstate(&error), "23001", "{sql}");
    }
    // An audit row from an earlier transaction opens nothing.
    let error = client
        .batch_execute(
            "BEGIN;
             SET LOCAL comic_pile.account_purge = 'on';
             DELETE FROM public.reader_history_records;",
        )
        .await
        .unwrap_err();
    assert_eq!(sqlstate(&error), "23001");
    client.batch_execute("ROLLBACK").await.unwrap();

    drop(client);
    scratch.drop_database().await;
}

#[tokio::test]
async fn setting_alone_opens_no_guard() {
    let (scratch, client) = migrated_and_seeded().await;
    let error = client
        .batch_execute(
            "BEGIN;
             SET LOCAL comic_pile.account_purge = 'on';
             DELETE FROM public.reader_history_records WHERE user_id = 7781002;",
        )
        .await
        .unwrap_err();
    assert_eq!(sqlstate(&error), "23001");
    client.batch_execute("ROLLBACK").await.unwrap();

    let error = client
        .batch_execute(
            "BEGIN;
             SET LOCAL comic_pile.account_purge = 'on';
             DELETE FROM public.global_cbl_personal_state_snapshots WHERE user_id = 7781002;",
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("immutable") || format!("{error:?}").contains("immutable"));
    client.batch_execute("ROLLBACK").await.unwrap();

    // Ordinary deletes still archive their rows.
    client
        .batch_execute("DELETE FROM public.events WHERE id = 7784003")
        .await
        .unwrap();
    assert_eq!(
        count(
            &client,
            "SELECT count(*) FROM public.reader_history_records"
        )
        .await,
        3
    );

    // PUBLIC can neither run the purge nor write its audit rows.
    assert_eq!(
        count(
            &client,
            "SELECT count(*) FROM aclexplode((SELECT proacl FROM pg_proc
                 WHERE oid = 'public.purge_account(integer, text)'::regprocedure))
             WHERE grantee = 0",
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &client,
            "SELECT count(*) FROM aclexplode((SELECT relacl FROM pg_class
                 WHERE oid = 'public.account_purges'::regclass))
             WHERE grantee = 0",
        )
        .await,
        0
    );

    drop(client);
    scratch.drop_database().await;
}

#[tokio::test]
async fn purge_refuses_shared_author_and_empty_reason() {
    let (scratch, client) = migrated_and_seeded().await;
    let before = real_rows(&client).await;

    let error = client
        .batch_execute("SELECT public.purge_account(7781003, 'test account')")
        .await
        .unwrap_err();
    assert_eq!(
        sqlstate(&error),
        "23001",
        "a definition other readers adopted blocks it"
    );

    let error = client
        .batch_execute("SELECT public.purge_account(7781002, '   ')")
        .await
        .unwrap_err();
    assert_eq!(sqlstate(&error), "22023");

    assert_eq!(real_rows(&client).await, before);
    assert_eq!(count(&client, "SELECT count(*) FROM public.users").await, 3);
    assert_eq!(
        count(&client, "SELECT count(*) FROM public.account_purges").await,
        0
    );

    drop(client);
    scratch.drop_database().await;
}
