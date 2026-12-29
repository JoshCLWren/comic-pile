#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{SystemTime, UNIX_EPOCH};

use comicpile_migrate::{connect, run};

fn admin_url() -> String {
    std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("MIGRATE_DATABASE_URL"))
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("RUST_ROLL_TEST_DATABASE_URL, MIGRATE_DATABASE_URL, or DATABASE_URL is required")
}

fn db_name(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{prefix}_{}_{}", std::process::id(), nanos)
}

fn with_db(url: &str, db: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    let prefix = base
        .rsplit_once('/')
        .map(|(prefix, _)| prefix)
        .expect("database url has path");
    match query {
        Some(query) => format!("{prefix}/{db}?{query}"),
        None => format!("{prefix}/{db}"),
    }
}

#[tokio::test]
async fn shared_entity_source_ids_enforce_identity_and_payload_arc() {
    let admin = admin_url();
    let temp_db = db_name("comicpile_shared_entities");
    let admin_client = connect(&admin).await.expect("connect admin db");
    admin_client
        .batch_execute(&format!("CREATE DATABASE \"{temp_db}\""))
        .await
        .expect("create temp db");

    let temp_url = with_db(&admin, &temp_db);
    let mut migrated = connect(&temp_url).await.expect("connect temp db");
    run(&mut migrated).await.expect("run migrations");

    migrated
        .batch_execute(
            "INSERT INTO public.comicvine_entities (kind, comicvine_id, name) \
             VALUES ('person', 1001, 'Dave Stewart')",
        )
        .await
        .expect("insert comicvine entity");

    let entity_a: i64 = migrated
        .query_one(
            "INSERT INTO public.entities (kind, display_name, normalized_name) \
             VALUES ('person', 'Dave Stewart', 'dave stewart') RETURNING id",
            &[],
        )
        .await
        .expect("insert entity a")
        .get(0);
    let entity_b: i64 = migrated
        .query_one(
            "INSERT INTO public.entities (kind, display_name, normalized_name) \
             VALUES ('person', 'Dave Stewart Duplicate', 'dave stewart duplicate') RETURNING id",
            &[],
        )
        .await
        .expect("insert entity b")
        .get(0);

    migrated
        .execute(
            "INSERT INTO public.entity_source_ids \
             (entity_id, source_kind, comicvine_entity_kind, comicvine_entity_id) \
             VALUES ($1, 'comicvine', 'person', 1001)",
            &[&entity_a],
        )
        .await
        .expect("insert first comicvine source mapping");

    let duplicate = migrated
        .execute(
            "INSERT INTO public.entity_source_ids \
             (entity_id, source_kind, comicvine_entity_kind, comicvine_entity_id) \
             VALUES ($1, 'comicvine', 'person', 1001)",
            &[&entity_b],
        )
        .await
        .expect_err("one provider id must not map to two entities");
    let duplicate_code = duplicate
        .as_db_error()
        .map(|err| err.code().code())
        .unwrap_or("");
    assert_eq!(
        duplicate_code, "23505",
        "duplicate should violate unique constraint: {duplicate}"
    );

    let two_payloads = migrated
        .execute(
            "INSERT INTO public.entity_source_ids \
             (entity_id, source_kind, comicvine_entity_kind, comicvine_entity_id, external_ref) \
             VALUES ($1, 'comicvine', 'person', 1001, 'also-a-ref')",
            &[&entity_a],
        )
        .await
        .expect_err("row with two source payloads must be rejected");
    let two_payloads_code = two_payloads
        .as_db_error()
        .map(|err| err.code().code())
        .unwrap_or("");
    assert_eq!(
        two_payloads_code, "23514",
        "two payloads should violate arc check: {two_payloads}"
    );

    drop(migrated);
    admin_client
        .batch_execute(&format!("DROP DATABASE \"{temp_db}\" WITH (FORCE)"))
        .await
        .expect("drop temp db");
}
