//! Scratch-database and real-migration harness shared by the #7647 migration
//! regression. Each test creates and drops its own database on the local
//! disposable server named by `MIGRATE_TEST_DATABASE_URL`.

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "local_server.rs"]
mod local_server;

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

pub struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    pub async fn create() -> Scratch {
        let name = format!(
            "migrate_test_cbl_snapshot_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        let url = with_database(&admin_url(), &name);
        Scratch { name, url }
    }

    pub async fn client(&self) -> Client {
        connect(&self.url).await.unwrap()
    }

    pub async fn drop_database(&self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {}", self.name))
            .await
            .unwrap();
    }
}

/// The repository's real migrations, sorted the way the runner applies them,
/// as `(version, filename stem, SQL)`.
pub fn real_migrations() -> Vec<(i32, String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut migrations: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("read migrations directory {}: {error}", dir.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem
                .split_once("__")
                .unwrap_or_else(|| panic!("invalid migration filename: {}", path.display()));
            let version: i32 = prefix
                .get(1..)
                .unwrap_or_else(|| panic!("invalid migration prefix: {}", path.display()))
                .parse()
                .unwrap_or_else(|_| panic!("invalid migration version: {}", path.display()));
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    migrations.sort_by_key(|(version, _, _)| *version);
    migrations
}

/// Version of the #7647 migration under test.
pub fn target_version(migrations: &[(i32, String, String)]) -> i32 {
    migrations
        .iter()
        .find(|(_, name, _)| name.ends_with("__cbl_replacement_snapshot_tables"))
        .map(|(version, _, _)| *version)
        .expect("the #7647 replacement snapshot migration exists")
}

/// The migrations that precede `version`: the schema the migration under test
/// starts from. Later migrations may depend on its tables, so they are not part
/// of that state.
pub fn migrations_before(
    migrations: &[(i32, String, String)],
    version: i32,
) -> Vec<(i32, String, String)> {
    migrations
        .iter()
        .filter(|(candidate, _, _)| *candidate < version)
        .cloned()
        .collect()
}

/// Refinery migrations, optionally excluding one version.
pub fn refinery_migrations(
    migrations: &[(i32, String, String)],
    exclude: Option<i32>,
) -> Vec<refinery::Migration> {
    migrations
        .iter()
        .filter(|(version, _, _)| Some(*version) != exclude)
        .map(|(_, name, sql)| refinery::Migration::unapplied(name, sql).unwrap())
        .collect()
}

pub async fn run_migrations(client: &mut Client, migrations: &[refinery::Migration]) {
    let mut runner = refinery::Runner::new(migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
}

pub async fn count(client: &Client, table: &str) -> i64 {
    client
        .query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
        .await
        .unwrap()
        .get(0)
}

/// Owner, one thread with three Issues, two external identities and one
/// Reading List: everything the snapshot FKs need.
pub async fn seed_parents(client: &Client) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username) VALUES (764700, 'snapshot-owner');
            INSERT INTO public.threads
              (id, user_id, title, issues_remaining, queue_position, status,
               manual_creator_credits, is_test, is_blocked, queue_position_is_manual,
               created_at)
            VALUES (764701, 764700, 'Alpha Flight', 3, 1, 'active',
                    '[]'::json, false, false, false, NOW());
            INSERT INTO public.issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (764710, 764701, '1', 'unread', NOW(), 0),
                   (764711, 764701, '2', 'unread', NOW(), 1),
                   (764712, 764701, '3', 'unread', NOW(), 2);
            INSERT INTO public.external_identities
              (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES (764720, 'comicvine', 'issue', '7647-cv-a', '{}'::json, NOW(), NOW()),
                   (764721, 'comicvine', 'issue', '7647-cv-b', '{}'::json, NOW(), NOW());
            INSERT INTO public.custom_cbl_lists
              (id, user_id, name, description, mode, created_at, updated_at,
               overlap_decisions_updated_at)
            VALUES (764730, 764700, 'Alpha Flight', 'target', 'loose', NOW(),
                    '2026-12-20 22:00:00.123456+00'::timestamptz, NOW());
            INSERT INTO public.cbl_sources
              (id, repository, revision_sha, synced_at, created_at, updated_at)
            VALUES (764749, 'example/repo', 'rev-source-7647', NOW(), NOW(), NOW());
            INSERT INTO public.cbl_source_lists
              (id, source_id, source_path, name, declared_issue_count,
               content_hash, revision_sha, active, created_at, updated_at)
            VALUES (764750, 764749, 'lists/alpha-flight.cbl', 'Alpha Flight', 3,
                    'hash-7647', 'rev-7647', true, NOW(), NOW());
            "#,
        )
        .await
        .unwrap();
}

/// Two snapshots covering the inventory variants: null/string description,
/// updated_at present/absent, overlap pair/empty, empty/full entries, multiple
/// checkpoint targets, response/undo response present/NULL, every mode.
pub async fn seed_snapshots(client: &Client) {
    seed_parents(client).await;
    client
        .batch_execute(
            r#"
            INSERT INTO public.custom_cbl_replacement_snapshots
              (id, user_id, list_id, source_list_id, source_revision_sha,
               source_content_hash, idempotency_key, list_version_before,
               list_version_after, before_state_json, after_state_json,
               response_json, undo_idempotency_key, undo_response_json,
               undone_at, created_at)
            VALUES
              (764740, 764700, 764730, 764750, 'rev-a', 'hash-a', 'idem-a', 0, 1,
               $json${"name":"Alpha Flight","description":"target","mode":"loose",
                 "entries":[
                   {"issue_id":764710,"position":0,"series_name":"Alpha Flight",
                    "issue_number":"1","is_checkpoint":true,
                    "checkpoint_target_issue_ids":[764711],"gate":"hold","skipped":true},
                   {"issue_id":764711,"position":1,"series_name":"Alpha Flight",
                    "issue_number":"2","is_checkpoint":false,
                    "checkpoint_target_issue_ids":[],"gate":"none","skipped":false}],
                 "overlap_decisions":[
                   {"continuing_external_identity_id":764720,
                    "waiting_external_identity_id":764721}]}$json$::jsonb,
               $json${"name":"Alpha Flight","description":null,"mode":"strict",
                 "updated_at":"2026-12-20 22:00:00.123456+00",
                 "entries":[
                   {"issue_id":764712,"position":0,"series_name":"Alpha Flight",
                    "issue_number":"3","is_checkpoint":false,
                    "checkpoint_target_issue_ids":[764710,764711],
                    "gate":"after_previous","skipped":false}],
                 "overlap_decisions":[]}$json$::jsonb,
               $json${"snapshot_id":764740,"target_list_id":764730,
                 "replayed":false,"updated_at":"2026-12-20 22:00:00.123456+00",
                 "applied_issue_ids":[764712],
                 "preserved_manual_issue_ids":[764710]}$json$::jsonb,
               'undo-a',
               $json${"snapshot_id":764740,"target_list_id":764730,
                 "replayed":false,"restored_issue_ids":[764711,764710],
                 "updated_at":"2026-12-20 23:00:00+00"}$json$::jsonb,
               NOW(), NOW()),
              (764741, 764700, 764730, 764750, 'rev-b', 'hash-b', NULL, 0, 1,
               $json${"name":"Alpha Flight","description":null,"mode":"unordered",
                 "entries":[],"overlap_decisions":[]}$json$::jsonb,
               $json${"name":"Alpha Flight","description":"kept","mode":"unordered",
                 "entries":[
                   {"issue_id":764710,"position":0,"series_name":"Alpha Flight",
                    "issue_number":"1","is_checkpoint":false,
                    "checkpoint_target_issue_ids":[],"gate":"none","skipped":false}],
                 "overlap_decisions":[]}$json$::jsonb,
               NULL, NULL, NULL, NULL, NOW());
            "#,
        )
        .await
        .unwrap();
}

pub async fn malformed_snapshot(client: &Client, case: &str) {
    let sql = match case {
        "entries not array" =>
            "UPDATE public.custom_cbl_replacement_snapshots
             SET before_state_json = '{\"entries\": {}}'::jsonb WHERE id = 764740",
        "dangling entry issue" =>
            "UPDATE public.custom_cbl_replacement_snapshots
             SET before_state_json = jsonb_set(before_state_json, '{entries,0,issue_id}', '999999'::jsonb)
             WHERE id = 764740",
        "dangling checkpoint target" =>
            "UPDATE public.custom_cbl_replacement_snapshots
             SET after_state_json = jsonb_set(after_state_json, '{entries,0,checkpoint_target_issue_ids}', '[999999]'::jsonb)
             WHERE id = 764740",
        "dangling response issue" =>
            "UPDATE public.custom_cbl_replacement_snapshots
             SET response_json = jsonb_set(response_json, '{applied_issue_ids}', '[999999]'::jsonb)
             WHERE id = 764740",
        "unparseable undo response updated_at" =>
            "UPDATE public.custom_cbl_replacement_snapshots
             SET undo_response_json = jsonb_set(undo_response_json, '{updated_at}', '\"not-a-time\"'::jsonb)
             WHERE id = 764740",
        "unparseable updated_at" =>
            "UPDATE public.custom_cbl_replacement_snapshots
             SET after_state_json = jsonb_set(after_state_json, '{updated_at}', '\"not-a-time\"'::jsonb)
             WHERE id = 764740",
        other => panic!("unknown malformed case {other}"),
    };
    client.batch_execute(sql).await.unwrap();
}
