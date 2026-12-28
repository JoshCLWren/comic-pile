#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the `tags.scope` CHECK constraint (#7913, part
//! of #7603): the stored scope vocabulary is exactly the two values the API
//! writes ('global', 'private'), and any other value fails with a
//! check-constraint error on INSERT and UPDATE.
//!
//! These tests only need the post-migration state, so each one clones the
//! fully-migrated template (see `support/migrated_template.rs`).

use comicpile_migrate::connect;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/migrated_template.rs"]
mod migrated_template;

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
            "migrate_test_tags_scope_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        migrated_template::create_migrated(&admin_url(), &name).await;
        let url = with_database(&admin_url(), &name);
        Scratch { name, url }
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

/// The two scopes the API writes insert cleanly and round-trip with the
/// owner shape the handlers use: global tags have no owner, private tags
/// belong to one reader.
#[tokio::test]
async fn documented_scopes_insert_and_round_trip() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (7913, 'scope-owner');
             INSERT INTO tags (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES (791301, 'Global tag', 'global tag', 'global', NULL, '#DC2626', NOW(), NOW()),
                    (791302, 'Private tag', 'private tag', 'private', 7913, '#F97316', NOW(), NOW());",
        )
        .await
        .unwrap();
    let rows = client
        .query(
            "SELECT scope, owner_user_id FROM tags WHERE id IN (791301, 791302) ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    let got: Vec<(String, Option<i32>)> = rows.iter().map(|row| (row.get(0), row.get(1))).collect();
    assert_eq!(
        got,
        vec![
            ("global".to_string(), None),
            ("private".to_string(), Some(7913)),
        ],
        "the documented scope vocabulary must keep working"
    );
    drop(client);
    db.drop_database().await;
}

/// The acceptance criterion: a tag with an unknown scope value fails with a
/// constraint error, on INSERT and on UPDATE, and the rejected row never
/// lands. Case and empty-string variants are unknown too.
#[tokio::test]
async fn unknown_scope_fails_with_a_constraint_error() {
    let db = Scratch::create().await;
    let client = db.client().await;
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (7913, 'scope-owner');
             INSERT INTO tags (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES (791303, 'Kept', 'kept', 'private', 7913, '#DC2626', NOW(), NOW());",
        )
        .await
        .unwrap();
    // Unknown values that fit the varchar(10) column reach the CHECK.
    for bad in ["shared", "GLOBAL", "", "pubic"] {
        let error = client
            .execute(
                "INSERT INTO tags (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
                 VALUES (791304, 'Bad', 'bad', $1, NULL, '#DC2626', NOW(), NOW())",
                &[&bad],
            )
            .await
            .unwrap_err();
        let db_error = error.as_db_error().expect("database error");
        assert_eq!(
            db_error.code(),
            &tokio_postgres::error::SqlState::CHECK_VIOLATION,
            "scope {bad:?} must fail as a check violation"
        );
        assert_eq!(
            db_error.constraint(),
            Some("ck_tags_scope"),
            "scope {bad:?} must fail on ck_tags_scope"
        );

        let error = client
            .execute("UPDATE tags SET scope = $1 WHERE id = 791303", &[&bad])
            .await
            .unwrap_err();
        let db_error = error.as_db_error().expect("database error");
        assert_eq!(
            db_error.code(),
            &tokio_postgres::error::SqlState::CHECK_VIOLATION,
            "updating to scope {bad:?} must fail as a check violation"
        );
        assert_eq!(
            db_error.constraint(),
            Some("ck_tags_scope"),
            "updating to scope {bad:?} must fail on ck_tags_scope"
        );
    }
    let count: i64 = client
        .query_one("SELECT count(*) FROM tags", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1, "no rejected row may land");
    drop(client);
    db.drop_database().await;
}

/// The issue body proposed `CHECK (scope IN ('adopter_participation',
/// 'global'))`, but no code writes 'adopter_participation' to tags (it is a
/// CBL snapshot JSON field), and at 21 characters it cannot fit the
/// varchar(10) column at all: PostgreSQL rejects it with a string-length
/// violation before the CHECK could ever see it. Pin that rejection so the
/// issue's own example value stays impossible to store.
#[tokio::test]
async fn the_issue_proposed_value_cannot_fit_the_column() {
    let db = Scratch::create().await;
    let client = db.client().await;
    let error = client
        .execute(
            "INSERT INTO tags (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES (791305, 'Bad', 'bad', 'adopter_participation', NULL, '#DC2626', NOW(), NOW())",
            &[],
        )
        .await
        .unwrap_err();
    let db_error = error.as_db_error().expect("database error");
    assert_eq!(
        db_error.code(),
        &tokio_postgres::error::SqlState::STRING_DATA_RIGHT_TRUNCATION,
        "'adopter_participation' exceeds varchar(10) before any CHECK applies"
    );
    drop(client);
    db.drop_database().await;
}
