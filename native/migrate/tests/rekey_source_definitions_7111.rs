#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7111 DB-backed regression for
//! `U1798259926__rekey_source_definitions_by_catalog`: an older source-backed
//! definition that equals its catalog gets the catalog key, the strict template
//! default, catalog positions and no adopter issue ids. A personal adaptation,
//! including one that differs only by waits or checkpoints, stays as it is,
//! existing adopters keep their list mode, ids stay stable, and a second run
//! changes nothing.

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;

const REKEY: i32 = 1798259926;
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
            "migrate_test_rekey_7111_{}_{}",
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

const MIGRATION_SQL: &str =
    include_str!("../migrations/U1798259926__rekey_source_definitions_by_catalog.sql");

/// The runtime key from `global_cbl/source_adoption.rs`, for one source list.
const CATALOG_KEY: &str = r#"
    SELECT 'source_list:' || $1::int::text || ':' || md5(COALESCE(jsonb_agg(
               jsonb_build_object('position', c."position", 'comic', c.comic)
               ORDER BY c."position", c.id), '[]'::jsonb)::text)
    FROM (
        SELECT se."position", se.id,
               CASE WHEN se.external_issue_identity_id IS NOT NULL THEN
                   'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id
               ELSE
                   'catalog:' || se.series_name || '|' || se.issue_number || '|' ||
                   COALESCE(se.volume_year::text, '') || '|' ||
                   COALESCE(se.publication_year::text, '') || '|' ||
                   COALESCE(esi.external_id, '')
               END AS comic
        FROM public.cbl_source_entries se
        LEFT JOIN public.external_identities ei ON ei.id = se.external_issue_identity_id
        LEFT JOIN public.external_identities esi ON esi.id = se.external_series_identity_id
        WHERE se.list_id = $1
    ) c"#;

async fn run_through(client: &mut Client, through: i32) -> Vec<i32> {
    let migrations: Vec<refinery::Migration> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() <= through)
        .collect();
    let mut runner = refinery::Runner::new(&migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    let report = runner.run_async(client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    report
        .applied_migrations()
        .iter()
        .map(|migration| migration.version())
        .collect()
}

/// Four catalogs of three comics. Definition 779801 equals catalog 779701 under
/// an old key. Definition 779802 holds two of catalog 779702's three comics: it
/// is a personal adaptation. Definitions 779805 and 779806 match their
/// catalogs' comics but carry a wait or checkpoint: they are adaptations too.
async fn seed(client: &Client) {
    client
        .batch_execute(
            "INSERT INTO public.users (id, username) VALUES (779501, 'rekey-reader');
             INSERT INTO public.threads (id, user_id, title, issues_remaining, queue_position, status)
             VALUES (779511, 779501, 'Rekey thread', 3, 1, 'active');
             INSERT INTO public.issues (id, thread_id, issue_number, status, created_at, position)
             VALUES (779521, 779511, '1', 'unread', NOW(), 1),
                    (779522, 779511, '2', 'unread', NOW(), 2),
                    (779523, 779511, '3', 'unread', NOW(), 3);
             INSERT INTO public.external_identities
                 (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (779601, 'comicvine', 'issue', '7796001', '{}', NOW(), NOW()),
                    (779602, 'comicvine', 'issue', '7796002', '{}', NOW(), NOW()),
                    (779603, 'comicvine', 'issue', '7796003', '{}', NOW(), NOW());
             INSERT INTO public.cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
             VALUES (779691, 'test/rekey', 'rev', NOW(), NOW(), NOW());
             INSERT INTO public.cbl_source_lists
                 (id, source_id, source_path, name, content_hash, revision_sha, active, created_at, updated_at)
             VALUES (779701, 779691, 'a.cbl', 'Equal', 'h1', 'rev', true, NOW(), NOW()),
                    (779702, 779691, 'b.cbl', 'Adapted', 'h2', 'rev', true, NOW(), NOW()),
                    (779703, 779691, 'c.cbl', 'Gated', 'h3', 'rev', true, NOW(), NOW()),
                    (779704, 779691, 'd.cbl', 'Checkpoint', 'h4', 'rev', true, NOW(), NOW());
             INSERT INTO public.cbl_source_entries
                 (list_id, position, series_name, issue_number, external_issue_identity_id, created_at)
             VALUES (779701, 10, 'Series', '1', 779601, NOW()),
                    (779701, 20, 'Series', '2', 779602, NOW()),
                    (779701, 30, 'Series', '3', 779603, NOW()),
                    (779702, 10, 'Series', '1', 779601, NOW()),
                    (779702, 20, 'Series', '2', 779602, NOW()),
                    (779702, 30, 'Series', '3', 779603, NOW()),
                    (779703, 10, 'Series', '1', 779601, NOW()),
                    (779703, 20, 'Series', '2', 779602, NOW()),
                    (779703, 30, 'Series', '3', 779603, NOW()),
                    (779704, 10, 'Series', '1', 779601, NOW()),
                    (779704, 20, 'Series', '2', 779602, NOW()),
                    (779704, 30, 'Series', '3', 779603, NOW());
             INSERT INTO public.custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
             VALUES (779751, 779501, 'Equal list', 'loose', NOW(), NOW()),
                    (779752, 779501, 'Adapted list', 'loose', NOW(), NOW()),
                    (779755, 779501, 'Gated list', 'loose', NOW(), NOW()),
                    (779756, 779501, 'Checkpoint list', 'loose', NOW(), NOW());
             INSERT INTO public.global_cbl_definitions
                 (id, definition_key, name, mode, authority_user_id,
                  authority_custom_cbl_list_id, source_cbl_source_list_id)
             VALUES (779801, 'source_list:779701:00000000000000000000000000000001', 'Equal', 'loose',
                     779501, 779751, 779701),
                    (779802, 'source_list:779702:00000000000000000000000000000002', 'Adapted', 'loose',
                     779501, 779752, 779702),
                    (779805, 'source_list:779703:00000000000000000000000000000003', 'Gated', 'loose',
                     779501, 779755, 779703),
                    (779806, 'source_list:779704:00000000000000000000000000000004', 'Checkpoint', 'loose',
                     779501, 779756, 779704);
             INSERT INTO public.global_cbl_definition_entries
                 (id, definition_id, position, issue_id, external_issue_identity_id, gate)
             VALUES (779811, 779801, 1, 779521, 779601, 'none'),
                    (779812, 779801, 2, 779522, 779602, 'none'),
                    (779813, 779801, 3, 779523, 779603, 'none'),
                    (779821, 779802, 1, 779521, 779601, 'none'),
                    (779822, 779802, 2, 779523, 779603, 'none');
             INSERT INTO public.global_cbl_definition_entries
                 (id, definition_id, position, issue_id, external_issue_identity_id, gate,
                  is_checkpoint, checkpoint_target_issue_ids)
             VALUES (779831, 779805, 1, 779521, 779601, 'hold', false, '[]'),
                    (779832, 779805, 2, 779522, 779602, 'none', false, '[]'),
                    (779833, 779805, 3, 779523, 779603, 'none', false, '[]'),
                    (779841, 779806, 1, 779521, 779601, 'none', true, '[779521]'),
                    (779842, 779806, 2, 779522, 779602, 'none', false, '[]'),
                    (779843, 779806, 3, 779523, 779603, 'none', false, '[]');
             INSERT INTO public.global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id)
             VALUES (779801, 779501, 779751), (779802, 779501, 779752),
                    (779805, 779501, 779755), (779806, 779501, 779756);",
        )
        .await
        .unwrap();
}

/// Every definition and entry the test checks, as comparable text.
async fn snapshot(client: &Client) -> Vec<String> {
    client
        .query(
            "SELECT format('def %s %s', d.id, d.definition_key) FROM public.global_cbl_definitions d
             UNION ALL
             SELECT format('entry %s %s %s %s %s', e.id, e.definition_id, e.position,
                           e.issue_id, e.external_issue_identity_id)
             FROM public.global_cbl_definition_entries e
             UNION ALL
             SELECT format('adoption %s %s', a.definition_id, a.custom_cbl_list_id)
             FROM public.global_cbl_definition_adoptions a
             ORDER BY 1",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect()
}

async fn key_of(client: &Client, definition_id: i32) -> String {
    client
        .query_one(
            "SELECT definition_key FROM public.global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0)
}

async fn entries_of(client: &Client, definition_id: i32) -> Vec<(i32, i32, Option<i32>)> {
    client
        .query(
            "SELECT id, position, issue_id FROM public.global_cbl_definition_entries
             WHERE definition_id = $1 ORDER BY position",
            &[&definition_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect()
}

async fn definition_mode(client: &Client, definition_id: i32) -> String {
    client
        .query_one(
            "SELECT mode FROM public.global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0)
}

async fn list_mode(client: &Client, list_id: i32) -> String {
    client
        .query_one(
            "SELECT mode FROM public.custom_cbl_lists WHERE id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0)
}

/// One entry's position, issue id, gate, checkpoint flag and non-empty checkpoint targets.
async fn entry_state(client: &Client, entry_id: i32) -> (i32, Option<i32>, String, bool, bool) {
    let row = client
        .query_one(
            "SELECT position, issue_id, gate, is_checkpoint,
                    checkpoint_target_issue_ids::jsonb <> '[]'::jsonb
             FROM public.global_cbl_definition_entries WHERE id = $1",
            &[&entry_id],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4))
}

#[tokio::test]
async fn equal_definition_takes_catalog_key_and_adaptation_stays() {
    let scratch = Scratch::create().await;
    let mut client = scratch.client().await;
    assert!(!run_through(&mut client, REKEY - 1).await.is_empty());
    seed(&client).await;
    assert_eq!(run_through(&mut client, REKEY).await, vec![REKEY]);

    let expected: String = client
        .query_one(CATALOG_KEY, &[&779701_i32])
        .await
        .unwrap()
        .get(0);
    assert_eq!(key_of(&client, 779801).await, expected);
    assert_eq!(
        entries_of(&client, 779801).await,
        vec![(779811, 10, None), (779812, 20, None), (779813, 30, None)],
        "entries keep their ids, take catalog positions and drop adopter issue ids"
    );
    assert_eq!(
        definition_mode(&client, 779801).await,
        "strict",
        "the rekeyed catalog definition gets the deterministic strict template default"
    );
    assert_eq!(
        list_mode(&client, 779751).await,
        "loose",
        "an existing adopter keeps their personal list mode"
    );
    assert_eq!(
        key_of(&client, 779802).await,
        "source_list:779702:00000000000000000000000000000002"
    );
    assert_eq!(
        entries_of(&client, 779802).await,
        vec![(779821, 1, Some(779521)), (779822, 2, Some(779523))],
        "a personal adaptation stays as it is"
    );
    assert_eq!(
        key_of(&client, 779805).await,
        "source_list:779703:00000000000000000000000000000003"
    );
    assert_eq!(
        entry_state(&client, 779831).await,
        (1, Some(779521), "hold".to_string(), false, false),
        "a wait is a personal adaptation and keeps its old key and gate"
    );
    assert_eq!(
        key_of(&client, 779806).await,
        "source_list:779704:00000000000000000000000000000004"
    );
    assert_eq!(
        entry_state(&client, 779841).await,
        (1, Some(779521), "none".to_string(), true, true),
        "a checkpoint is a personal adaptation and keeps its old key and checkpoint"
    );

    // Second run on the same data: nothing changes.
    let after_first = snapshot(&client).await;
    assert!(after_first.contains(&"adoption 779801 779751".to_string()));
    client.batch_execute(MIGRATION_SQL).await.unwrap();
    assert_eq!(snapshot(&client).await, after_first);

    drop(client);
    scratch.drop_database().await;
}

/// A definition that already has the catalog key blocks a second one from
/// taking it, so the unique key never fails the migration.
#[tokio::test]
async fn existing_catalog_key_is_never_duplicated() {
    let scratch = Scratch::create().await;
    let mut client = scratch.client().await;
    run_through(&mut client, REKEY - 1).await;
    seed(&client).await;
    let catalog_key: String = client
        .query_one(CATALOG_KEY, &[&779701_i32])
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "INSERT INTO public.global_cbl_definitions
                 (id, definition_key, name, mode, authority_user_id, source_cbl_source_list_id)
             VALUES (779803, $1, 'New', 'strict', 779501, 779701)",
            &[&catalog_key],
        )
        .await
        .unwrap();
    let before = snapshot(&client).await;
    assert_eq!(run_through(&mut client, REKEY).await, vec![REKEY]);
    assert_eq!(snapshot(&client).await, before);

    drop(client);
    scratch.drop_database().await;
}

#[tokio::test]
async fn rekey_waits_for_an_in_flight_canonical_adoption() {
    let scratch = Scratch::create().await;
    let mut observer = scratch.client().await;
    run_through(&mut observer, REKEY - 1).await;
    seed(&observer).await;
    let before = entries_of(&observer, 779801).await;
    let canonical: String = observer
        .query_one(CATALOG_KEY, &[&779701_i32])
        .await
        .unwrap()
        .get(0);

    let mut writer = scratch.client().await;
    let adoption = writer.transaction().await.unwrap();
    adoption
        .execute(
            "INSERT INTO public.global_cbl_definitions
                 (id, definition_key, name, mode, authority_user_id, source_cbl_source_list_id)
             VALUES (779803, $1, 'New', 'strict', 779501, 779701)",
            &[&canonical],
        )
        .await
        .unwrap();

    let migrator = scratch.client().await;
    migrator
        .batch_execute("SET lock_timeout = '15s'")
        .await
        .unwrap();
    let pid: i32 = migrator
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .unwrap()
        .get(0);
    let rekey = tokio::spawn(async move { migrator.batch_execute(MIGRATION_SQL).await });
    let waiting_mode: String = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if let Some(row) = observer
                .query_opt(
                    "SELECT mode FROM pg_locks WHERE pid = $1 AND NOT granted LIMIT 1",
                    &[&pid],
                )
                .await
                .unwrap()
            {
                break row.get(0);
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the migration must reach a real lock wait before the test releases the writer");
    adoption.commit().await.unwrap();
    let result = rekey.await.unwrap();
    assert_eq!(waiting_mode, "ExclusiveLock", "{result:?}");
    result.unwrap();
    assert_ne!(key_of(&observer, 779801).await, canonical);
    assert_eq!(key_of(&observer, 779803).await, canonical);
    assert_eq!(entries_of(&observer, 779801).await, before);

    drop(observer);
    scratch.drop_database().await;
}

#[tokio::test]
async fn rekey_keeps_the_catalog_key_and_positions_from_one_snapshot() {
    let scratch = Scratch::create().await;
    let mut client = scratch.client().await;
    run_through(&mut client, REKEY - 1).await;
    seed(&client).await;
    let selected_key: String = client
        .query_one(CATALOG_KEY, &[&779701_i32])
        .await
        .unwrap()
        .get(0);
    // Deterministically replace the authored positions after the candidate
    // temp table is built, before any subsequent statement can read the catalog.
    client.batch_execute(
        "CREATE FUNCTION public.test_advance_rekey_catalog() RETURNS event_trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF to_regclass('pg_temp.tmp_rekey_7111') IS NOT NULL THEN
                 UPDATE public.cbl_source_entries SET position = position + 100
                 WHERE list_id = 779701 AND position < 100;
             END IF;
         END $$;
         CREATE EVENT TRIGGER test_advance_rekey_catalog ON ddl_command_end
         WHEN TAG IN ('CREATE TABLE AS') EXECUTE FUNCTION public.test_advance_rekey_catalog();",
    ).await.unwrap();

    client.batch_execute(MIGRATION_SQL).await.unwrap();
    let revised_key: String = client
        .query_one(CATALOG_KEY, &[&779701_i32])
        .await
        .unwrap()
        .get(0);
    assert_ne!(selected_key, revised_key, "the revision was injected");
    assert_eq!(key_of(&client, 779801).await, selected_key);
    assert_eq!(
        entries_of(&client, 779801).await,
        vec![(779811, 10, None), (779812, 20, None), (779813, 30, None)],
        "the old key must keep the old catalog positions"
    );

    drop(client);
    scratch.drop_database().await;
}
