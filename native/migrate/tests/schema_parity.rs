#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Fresh-install vs incremental-upgrade parity for the migration set.
//!
//! The schema expectation is derived at test time (no committed golden
//! dump), but comparing two dumps from the same derivation path would be
//! tautological. This test instead proves three independent properties:
//!
//! 1. Parity: a fresh empty database that applies every migration and a
//!    database first brought to an earlier production state
//!    (`V1`..=`V21`, seeded with representative rows) and then upgraded
//!    with only the remaining migrations reach the identical normalized
//!    schema. A migration that only works on fresh installs, or only on
//!    upgraded ones, fails here.
//! 2. Intended schema: explicit assertions on the objects the recent
//!    migrations (`V22` roll tag filters, `V23` issue on-sale date,
//!    `V24` reader-history protection) are supposed to create, derived
//!    from those migrations' intent — not from dump equality. A
//!    migration that silently does nothing fails here.
//! 3. Data preservation: rows seeded pre-upgrade in the tables those
//!    migrations touch survive semantically — counts, key values, and
//!    the backfill posture the migrations define (`V23` fabricates no
//!    date; existing rows stay `NULL`).
//!
//! Each path uses its own scratch database on the local disposable
//! server named by `MIGRATE_TEST_DATABASE_URL`.

use comicpile_migrate::{connect, embedded_versions, run};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/schema_dump.rs"]
mod schema_dump;
use schema_dump::{first_diff_context, normalize_schema_dump, pg_dump_schema};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// An earlier production state, through `V21` (the pre-`V22` state). Main
/// has since advanced to `V24`, so this is deliberately not "the previous
/// main's set": keeping the split at 21 makes the upgrade leg exercise
/// `V22`–`V24` on seeded rows, exactly as a production database at that
/// earlier state would.
const PRE_V22_THROUGH: i32 = 21;

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("RUST_ROLL_TEST_DATABASE_URL"))
        .expect("MIGRATE_TEST_DATABASE_URL or RUST_ROLL_TEST_DATABASE_URL is required for migration runner tests");
    local_server::assert_local_server(&url);
    url
}

fn with_database(url: &str, database: &str) -> String {
    let head = url.rsplit_once('/').expect("URL has a database path").0;
    let tail = url.rsplit_once('/').unwrap().1;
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
            "migrate_test_parity_{}_{}",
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

fn migration_version(path: &std::path::Path) -> i32 {
    let stem = path.file_stem().unwrap().to_str().unwrap();
    let (_, rest) = stem.split_at(1);
    rest.split("__")
        .next()
        .unwrap()
        .parse()
        .unwrap_or_else(|_| panic!("invalid migration filename: {}", path.display()))
}

/// Migrations through `through`, loaded from the same files the binary
/// embeds, for bring-up of the previous-main leg.
fn migrations_through(through: i32) -> Vec<refinery::Migration> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("read migrations directory {}: {error}", dir.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .collect();
    paths.sort_by_key(|path| migration_version(path));
    paths
        .into_iter()
        .filter(|path| migration_version(path) <= through)
        .map(|path| {
            let sql = std::fs::read_to_string(&path).unwrap();
            let name = path.file_stem().unwrap().to_str().unwrap().to_string();
            refinery::Migration::unapplied(&name, &sql).unwrap()
        })
        .collect()
}

async fn apply_through(client: &mut Client, through: i32) {
    let migrations = migrations_through(through);
    assert!(
        !migrations.is_empty(),
        "previous-main leg must apply a non-empty migration prefix"
    );
    let mut runner = refinery::Runner::new(&migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
}

async fn has_object(client: &Client, relation: &str) -> bool {
    let row = client
        .query_one("SELECT to_regclass($1) IS NOT NULL", &[&relation])
        .await
        .unwrap();
    row.get::<_, bool>(0)
}

async fn has_column(client: &Client, table: &str, column: &str) -> bool {
    let row = client
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = $1 AND column_name = $2)",
            &[&table, &column],
        )
        .await
        .unwrap();
    row.get::<_, bool>(0)
}

async fn column_type(client: &Client, table: &str, column: &str) -> String {
    let row = client
        .query_one(
            "SELECT data_type FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = $1 AND column_name = $2",
            &[&table, &column],
        )
        .await
        .unwrap();
    row.get::<_, String>(0)
}

/// Seed rows that are valid before V22 and on the current schema, including
/// a strict personal adoption of a shared loose definition.
async fn seed_pre_v22_rows(client: &Client) {
    client
        .batch_execute(
            "INSERT INTO public.users (id, username) \
             VALUES (9101, 'parity-owner'), (9102, 'parity-other'); \
             INSERT INTO public.threads \
               (id, user_id, title, format, issues_remaining, queue_position, status) \
             VALUES (910100, 9101, 'Parity thread', 'Comic', 7, 3, 'active'); \
             INSERT INTO public.issues \
               (id, thread_id, issue_number, status, position, read_at, created_at) \
             VALUES (910101, 910100, '1', 'unread', 1, NULL, NOW()), \
                    (910102, 910100, '2', 'read', 2, NOW(), NOW()); \
             INSERT INTO public.custom_cbl_lists (id, user_id, name, mode, created_at, updated_at) \
             VALUES (910110, 9101, 'Owner copy', 'loose', NOW(), NOW()), \
                    (910210, 9102, 'Reader copy', 'strict', NOW(), NOW()); \
             INSERT INTO public.global_cbl_definitions \
               (id, definition_key, name, mode, authority_user_id, authority_custom_cbl_list_id) \
             VALUES (910120, 'parity:shared', 'Shared template', 'loose', 9101, 910110); \
             INSERT INTO public.global_cbl_definition_adoptions \
               (id, definition_id, user_id, custom_cbl_list_id) \
             VALUES (910121, 910120, 9101, 910110), (910122, 910120, 9102, 910210);",
        )
        .await
        .unwrap();
}

async fn assert_shared_adoption_modes(client: &Client) {
    let modes: Vec<(i32, i32, String, String)> = client
        .query(
            "SELECT p.user_id, p.id, p.mode, d.mode \
             FROM public.custom_cbl_lists p \
             JOIN public.global_cbl_definition_adoptions a \
               ON a.custom_cbl_list_id = p.id AND a.user_id = p.user_id \
             JOIN public.global_cbl_definitions d ON d.id = a.definition_id \
             WHERE d.id = 910120 ORDER BY p.user_id",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        modes,
        [
            (9101, 910110, "loose".to_owned(), "loose".to_owned()),
            (9102, 910210, "strict".to_owned(), "loose".to_owned()),
        ],
    );
}

#[tokio::test]
async fn fresh_install_and_incremental_upgrade_reach_parity_schema() {
    let versions = embedded_versions();
    for recent in [PRE_V22_THROUGH, 22, 23, 24, 1_797_433_493, 1_797_536_572] {
        assert!(
            versions.contains(&recent),
            "parity split expects migration V{recent} to be embedded"
        );
    }
    let expected_upgrade: Vec<i32> = versions
        .iter()
        .copied()
        .filter(|version| *version > PRE_V22_THROUGH)
        .collect();

    // (a) Fresh install: empty database, every migration.
    let fresh = Scratch::create().await;
    let mut client = fresh.client().await;
    let fresh_report = run(&mut client).await.unwrap();
    assert_eq!(fresh_report.applied, versions);
    seed_pre_v22_rows(&client).await;
    assert_shared_adoption_modes(&client).await;
    drop(client);
    let fresh_schema = normalize_schema_dump(&pg_dump_schema(&fresh.url));
    fresh.drop_database().await;

    // (b) Incremental upgrade: the pre-`V22` production state, seeded
    // rows, then only the remaining migrations via the production runner.
    let upgraded = Scratch::create().await;
    let mut client = upgraded.client().await;
    apply_through(&mut client, PRE_V22_THROUGH).await;
    seed_pre_v22_rows(&client).await;
    assert!(
        !has_column(&client, "issues", "on_sale_date").await,
        "seed state must be the pre-`V22` production schema (no V23 column yet)"
    );

    let upgrade_report = run(&mut client).await.unwrap();
    assert_eq!(
        upgrade_report.applied, expected_upgrade,
        "upgrade leg must apply only the post-split migrations"
    );
    assert!(
        upgrade_report.adopted.is_empty(),
        "a refinery-managed previous-main database adopts nothing"
    );

    // (3) Data preservation: seeded rows survive semantically.
    assert_shared_adoption_modes(&client).await;
    let user_count: i64 = client
        .query_one(
            "SELECT count(*) FROM public.users WHERE id IN (9101, 9102)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(user_count, 2, "seeded users must survive the upgrade");
    let owner: String = client
        .query_one("SELECT username FROM public.users WHERE id = 9101", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(owner, "parity-owner");
    let thread_row = client
        .query_one(
            "SELECT title, status, issues_remaining FROM public.threads WHERE id = 910100",
            &[],
        )
        .await
        .unwrap();
    let title: String = thread_row.get(0);
    let status: String = thread_row.get(1);
    let remaining: i32 = thread_row.get(2);
    assert_eq!(
        (title.as_str(), status.as_str(), remaining),
        ("Parity thread", "active", 7),
        "seeded thread must survive the upgrade unchanged"
    );
    let issue_count: i64 = client
        .query_one(
            "SELECT count(*) FROM public.issues WHERE thread_id = 910100",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(issue_count, 2, "seeded issues must survive the upgrade");

    // (2) Intended schema + behavior, per recent migration.

    // V22 created roll_tag_filters; head keeps owner row+mode while U1797996003
    // drops legacy array columns after roll_tag_filter_tags became canonical.
    assert!(
        has_object(&client, "public.roll_tag_filters").await,
        "roll_tag_filters must exist at head"
    );
    for column in ["user_id", "include_mode", "updated_at"] {
        assert!(
            has_column(&client, "roll_tag_filters", column).await,
            "head roll_tag_filters must have column {column}"
        );
    }
    for removed in ["include_tag_ids", "exclude_tag_ids"] {
        assert!(
            !has_column(&client, "roll_tag_filters", removed).await,
            "legacy {removed} column must be dropped at head"
        );
    }
    assert!(
        has_object(&client, "public.roll_tag_filter_tags").await,
        "roll_tag_filter_tags join table must exist at head"
    );
    client
        .execute(
            "INSERT INTO public.roll_tag_filters (user_id) VALUES (9101)",
            &[],
        )
        .await
        .unwrap();
    let mode: String = client
        .query_one(
            "SELECT include_mode FROM public.roll_tag_filters WHERE user_id = 9101",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mode, "any", "default include_mode must remain neutral");
    let join_rows: i64 = client
        .query_one(
            "SELECT count(*) FROM public.roll_tag_filter_tags WHERE user_id = 9101",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(join_rows, 0, "a default filter row has no join-table tags");
    assert!(
        client
            .execute(
                "INSERT INTO public.roll_tag_filters (user_id) VALUES (999999)",
                &[]
            )
            .await
            .is_err(),
        "roll_tag_filters.user_id must reference users(id)"
    );

    // V23: issues.on_sale_date is a real date column; pre-existing rows
    // stay NULL (the migration fabricates no date).
    assert_eq!(
        column_type(&client, "issues", "on_sale_date").await,
        "date",
        "V23 must add issues.on_sale_date as a date column"
    );
    let seeded_sale_date: Option<String> = client
        .query_one(
            "SELECT on_sale_date::text FROM public.issues WHERE id = 910101",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        seeded_sale_date, None,
        "V23 must not backfill a fabricated on-sale date"
    );
    client
        .execute(
            "UPDATE public.issues SET on_sale_date = DATE '2026-01-15' WHERE id = 910101",
            &[],
        )
        .await
        .unwrap();
    let stored_sale_date: Option<String> = client
        .query_one(
            "SELECT on_sale_date::text FROM public.issues WHERE id = 910101",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(stored_sale_date.as_deref(), Some("2026-01-15"));

    // V24: append-only reader-history journal, its indexes/view/
    // functions/triggers, archival on issue deletion, and immutability.
    assert!(
        has_object(&client, "public.reader_history_records").await,
        "V24 must create reader_history_records"
    );
    assert!(
        has_object(&client, "public.reader_history_events").await,
        "V24 must create the reader_history_events view"
    );
    let journal_indexes: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_indexes WHERE schemaname = 'public' AND indexname IN \
             ('ix_reader_history_records_issue', 'ix_reader_history_records_thread', \
              'ix_reader_history_records_source', 'ix_reader_history_records_user')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        journal_indexes, 4,
        "V24 must create its four journal indexes"
    );
    let journal_functions: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_proc WHERE proname IN \
             ('archive_reader_history', 'reader_history_records_immutable')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        journal_functions, 2,
        "V24 must create both journal functions"
    );
    let journal_triggers: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_trigger WHERE NOT tgisinternal AND tgname IN \
             ('tr_issues_reader_history', 'tr_events_reader_history_delete', \
              'tr_reader_history_records_immutable')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(journal_triggers, 3, "V24 must create its journal triggers");

    client
        .execute("DELETE FROM public.issues WHERE id = 910101", &[])
        .await
        .unwrap();
    let archived: i64 = client
        .query_one(
            "SELECT count(*) FROM public.reader_history_records \
             WHERE source_table = 'issues' AND source_id = 910101 \
               AND operation = 'delete' AND issue_id IS NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        archived, 1,
        "V24 must archive a deleted issue into the journal (issue_id nulled by the #7598 FK on delete)"
    );
    assert!(
        client
            .execute(
                "UPDATE public.reader_history_records SET reason = 'tamper'",
                &[],
            )
            .await
            .is_err(),
        "V24 journal rows must be immutable to ordinary updates"
    );

    // (1) Parity: the upgraded schema equals the fresh-install schema.
    drop(client);
    let upgraded_schema = normalize_schema_dump(&pg_dump_schema(&upgraded.url));
    upgraded.drop_database().await;
    if fresh_schema != upgraded_schema {
        panic!(
            "fresh-install and incremental-upgrade schemas diverged\n\n{}",
            first_diff_context(&fresh_schema, &upgraded_schema)
        );
    }
}
