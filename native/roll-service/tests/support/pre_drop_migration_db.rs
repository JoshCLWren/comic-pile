//! Scratch DB migrated to just before a given migration version.
//! Used by tests that replay an old migration's SQL on the schema it expected.

use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    std::env::var("RUST_ROLL_TEST_DATABASE_URL").expect("RUST_ROLL_TEST_DATABASE_URL is required")
}

fn assert_local(url: &str) {
    let rest = url
        .strip_prefix("postgresql://")
        .or_else(|| url.strip_prefix("postgres://"))
        .unwrap_or(url);
    let (main, query) = rest.split_once('?').unwrap_or((rest, ""));
    let authority = main.split('/').next().unwrap_or("");
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let mut hosts: Vec<String> = hostport
        .split(',')
        .map(|h| match h.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or("").to_string(),
            None => h.rsplit_once(':').map_or(h, |(h, _)| h).to_string(),
        })
        .collect();
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("host=") {
            hosts.push(value.to_string());
        }
    }
    assert!(
        hosts.iter().all(|host| matches!(
            host.as_str(),
            "" | "localhost" | "127.0.0.1" | "::1" | "[::1]"
        )),
        "refusing to touch a non-local test database: {url}"
    );
}

fn with_database(url: &str, database: &str) -> String {
    let (head, tail) = url.rsplit_once('/').expect("URL has a database path");
    format!(
        "{head}/{database}{}",
        tail.find('?').map_or("", |index| &tail[index..])
    )
}

async fn connect(url: &str) -> Client {
    let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
}

pub struct ScratchDb {
    name: String,
    admin: String,
}

impl ScratchDb {
    /// Create a fresh DB and apply every real migration with version < `before`.
    pub async fn migrated_before(before: i32) -> Self {
        let admin = admin_url();
        assert_local(&admin);
        let name = format!(
            "roll_migtest_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let admin_client = connect(&admin).await;
        admin_client
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        let url = with_database(&admin, &name);
        let client = connect(&url).await;
        for (_, sql) in migrations_before(before) {
            client.batch_execute(&sql).await.unwrap();
        }
        // U1798310288 dropped row_data but left reader_history triggers referencing
        // it; U1798416100 restores archive_reader_history() with row_data later on
        // the full migration path. Apply the post-drop trigger repair when the
        // pre-target window includes the broken state.
        if before > 1798310288 {
            let repair = include_str!(
                "../../../migrate/migrations/U1798451800__fix_reader_history_triggers_after_row_data_drop.sql"
            );
            client.batch_execute(repair).await.unwrap();
        }
        // Migrations may seed reference rows; tests expect a clean slate like reset_for_test.
        client
            .batch_execute(
                "DO $$ DECLARE r record; BEGIN                  FOR r IN (SELECT tablename FROM pg_tables WHERE schemaname='public') LOOP                    EXECUTE 'TRUNCATE TABLE public.' || quote_ident(r.tablename) || ' RESTART IDENTITY CASCADE';                  END LOOP; END $$;",
            )
            .await
            .unwrap();
        Self { name, admin }
    }

    pub fn url(&self) -> String {
        with_database(&self.admin, &self.name)
    }

    pub async fn client(&self) -> Client {
        connect(&self.url()).await
    }

    pub async fn admin_client(&self) -> Client {
        connect(&self.url()).await
    }

    pub async fn drop_database(self) {
        let admin = connect(&self.admin).await;
        admin
            .batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .await
            .unwrap();
    }
}

fn migrations_before(before: i32) -> Vec<(i32, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrate/migrations");
    let mut migrations: Vec<(i32, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "sql"))
        .map(|p| {
            let stem = p.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem
                .split_once("__")
                .unwrap_or_else(|| panic!("bad migration name: {}", p.display()));
            let version: i32 = prefix[1..]
                .parse()
                .unwrap_or_else(|_| panic!("bad version: {}", p.display()));
            (version, std::fs::read_to_string(&p).unwrap())
        })
        .filter(|(v, _)| *v < before)
        .collect();
    migrations.sort_by_key(|(v, _)| *v);
    migrations
}
