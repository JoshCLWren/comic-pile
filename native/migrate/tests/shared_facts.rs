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
async fn shared_facts_enforce_uniqueness_origin_arc_and_subject_cascade() {
    let admin = admin_url();
    let temp_db = db_name("comicpile_shared_facts");
    let admin_client = connect(&admin).await.expect("connect admin db");
    admin_client
        .batch_execute(&format!("CREATE DATABASE \"{temp_db}\""))
        .await
        .expect("create temp db");

    let temp_url = with_db(&admin, &temp_db);
    let mut migrated = connect(&temp_url).await.expect("connect temp db");
    run(&mut migrated).await.expect("run migrations");

    let series_identity: i32 = migrated
        .query_one(
            "INSERT INTO public.external_identities \
             (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', 'series-200', '{}'::json, now(), now()) \
             RETURNING id",
            &[],
        )
        .await
        .expect("insert series identity")
        .get(0);
    let issue_identity: i32 = migrated
        .query_one(
            "INSERT INTO public.external_identities \
             (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', 'issue-300', '{}'::json, now(), now()) \
             RETURNING id",
            &[],
        )
        .await
        .expect("insert issue identity")
        .get(0);

    let series_id: i64 = migrated
        .query_one(
            "INSERT INTO public.catalog_series \
             (canonical_external_identity_id, created_at, updated_at) \
             VALUES ($1, now(), now()) RETURNING id",
            &[&series_identity],
        )
        .await
        .expect("insert catalog series")
        .get(0);
    let issue_id: i64 = migrated
        .query_one(
            "INSERT INTO public.catalog_issues \
             (canonical_external_identity_id, catalog_series_id, created_at, updated_at) \
             VALUES ($1, $2, now(), now()) RETURNING id",
            &[&issue_identity, &series_id],
        )
        .await
        .expect("insert catalog issue")
        .get(0);

    let entity_id: i64 = migrated
        .query_one(
            "INSERT INTO public.entities (kind, display_name, normalized_name) \
             VALUES ('person', 'Dave Stewart', 'dave stewart') RETURNING id",
            &[],
        )
        .await
        .expect("insert entity")
        .get(0);

    let fact_id: i64 = migrated
        .query_one(
            "INSERT INTO public.facts \
             (subject_catalog_issue_id, entity_id, role, fact_kind) \
             VALUES ($1, $2, 'colorist', 'credit') RETURNING id",
            &[&issue_id, &entity_id],
        )
        .await
        .expect("insert fact")
        .get(0);

    let duplicate = migrated
        .execute(
            "INSERT INTO public.facts \
             (subject_catalog_issue_id, entity_id, role, fact_kind) \
             VALUES ($1, $2, 'colorist', 'credit')",
            &[&issue_id, &entity_id],
        )
        .await
        .expect_err("same fact cannot be stored twice");
    let duplicate_code = duplicate
        .as_db_error()
        .map(|err| err.code().code())
        .unwrap_or("");
    assert_eq!(
        duplicate_code, "23505",
        "duplicate fact should violate unique constraint: {duplicate}"
    );

    let two_origins = migrated
        .execute(
            "INSERT INTO public.fact_sources \
             (fact_id, source_kind, gcd_source_ref, file_scan_ref, source_record_ref) \
             VALUES ($1, 'gcd', 'gcd:123', 'scan:123', 'gcd:123')",
            &[&fact_id],
        )
        .await
        .expect_err("row with two origins must be rejected");
    let two_origins_code = two_origins
        .as_db_error()
        .map(|err| err.code().code())
        .unwrap_or("");
    assert_eq!(
        two_origins_code, "23514",
        "two origins should violate origin arc check: {two_origins}"
    );

    migrated
        .execute(
            "DELETE FROM public.catalog_issues WHERE id = $1",
            &[&issue_id],
        )
        .await
        .expect("delete subject issue");

    let remaining: i64 = migrated
        .query_one(
            "SELECT COUNT(*) FROM public.facts WHERE id = $1",
            &[&fact_id],
        )
        .await
        .expect("count facts")
        .get(0);
    assert_eq!(remaining, 0, "deleting a subject must remove its facts");

    drop(migrated);
    admin_client
        .batch_execute(&format!("DROP DATABASE \"{temp_db}\" WITH (FORCE)"))
        .await
        .expect("drop temp db");
}
