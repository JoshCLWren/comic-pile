use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::{Client, NoTls};

#[path = "migrated_template.rs"]
#[allow(dead_code)] // shared support module: not every includer uses it
mod migrated_template;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("RUST_ROLL_TEST_DATABASE_URL"))
        .expect("MIGRATE_TEST_DATABASE_URL or RUST_ROLL_TEST_DATABASE_URL is required for migration runner tests");
    let rest = url
        .strip_prefix("postgresql://")
        .or_else(|| url.strip_prefix("postgres://"))
        .expect("MIGRATE_TEST_DATABASE_URL must be a postgres:// URL");
    let (authority, _) = rest.split_once('/').expect("URL has a database path");
    let hosts: Vec<String> = authority
        .rsplit_once('@')
        .map_or(authority, |(_, hostport)| hostport)
        .split(',')
        .map(|host| {
            host.rsplit_once(':')
                .map_or(host, |(host, _)| host)
                .to_string()
        })
        .collect();
    let local =
        |host: &str| host.starts_with('/') || matches!(host, "localhost" | "127.0.0.1" | "::1");
    assert!(
        !hosts.is_empty() && hosts.iter().all(|host| local(host)),
        "REFUSING to run destructive migration tests: MIGRATE_TEST_DATABASE_URL must point at a \
         local disposable Postgres (localhost/127.0.0.1/::1/unix socket)"
    );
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
    /// Fully-migrated clone (see `support/migrated_template.rs`). Only
    /// for tests whose `run()` was unasserted setup; tests asserting
    /// runner behavior from an empty or partial state keep `create()`.
    #[allow(dead_code)] // shared support module: not every includer uses it
    pub async fn create_migrated() -> Scratch {
        let name = format!(
            "migrate_test_{}_{seq}",
            std::process::id(),
            seq = NEXT.fetch_add(1, Ordering::SeqCst)
        );
        migrated_template::create_migrated(&admin_url(), &name).await;
        Scratch {
            url: with_database(&admin_url(), &name),
            name,
        }
    }

    #[allow(dead_code)] // shared support module: not every includer uses it
    pub async fn create() -> Scratch {
        let name = format!(
            "migrate_test_{}_{seq}",
            std::process::id(),
            seq = NEXT.fetch_add(1, Ordering::SeqCst)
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

    pub async fn client(&self) -> Client {
        let (client, connection) = tokio_postgres::connect(&self.url, NoTls)
            .await
            .expect("scratch database connection");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
    }

    #[allow(dead_code)]
    pub async fn drop_database(self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .await
            .unwrap();
    }
}
