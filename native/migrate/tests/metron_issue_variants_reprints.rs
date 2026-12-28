#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Verify #7806 variant/reprint Metron facts: typed rows, real FK/PK indexes,
//! external-id remote keys, and no JSON.
#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;
use tokio_postgres::error::SqlState;

const TYPED: &str = include_str!("../migrations/U1797819713__comicvine_typed_tables.sql");
const NORMALIZE: &str =
    include_str!("../migrations/U1797860157__comicvine_normalize_and_backfill.sql");
const BASE: &str = include_str!("../migrations/U1798053197__metron_publishing_facts.sql");
const MIGRATION: &str =
    include_str!("../migrations/U1798310027__metron_issue_variants_reprints.sql");

#[tokio::test]
async fn metron_variant_and_reprint_rows_require_facts_and_cascade() {
    let db = receipt_scratch::Scratch::create().await;
    let client = db.client().await;
    client
        .batch_execute(
            "CREATE TABLE public.external_identities (
            id integer PRIMARY KEY, provider text NOT NULL, entity_type text NOT NULL,
            external_id text NOT NULL, metadata_json json NOT NULL,
            created_at timestamptz NOT NULL DEFAULT now(),
            updated_at timestamptz NOT NULL DEFAULT now()
        );",
        )
        .await
        .unwrap();
    client.batch_execute(TYPED).await.unwrap();
    client.batch_execute(NORMALIZE).await.unwrap();
    client.batch_execute(BASE).await.unwrap();
    client.batch_execute(MIGRATION).await.unwrap();
    client
        .batch_execute(
            r#"INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json)
               VALUES (1, 'comicvine', 'issue', '4000-10', '{}');
               INSERT INTO public.metron_issue_facts (external_identity_id, metron_issue_key)
               VALUES (1, 100);
               INSERT INTO public.metron_issue_variants (external_identity_id, variant_metron_issue_id)
               VALUES (1, 200), (1, 201);
               INSERT INTO public.metron_issue_reprints (external_identity_id, reprint_metron_issue_id)
               VALUES (1, 300);"#,
        )
        .await
        .unwrap();

    let variants = client
        .query_one(
            "SELECT count(*) FROM public.metron_issue_variants WHERE external_identity_id = 1",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(variants.get::<_, i64>(0), 2);

    for (table, col) in [
        ("metron_issue_variants", "variant_metron_issue_id"),
        ("metron_issue_reprints", "reprint_metron_issue_id"),
    ] {
        let orphan = client
            .batch_execute(&format!(
                "INSERT INTO public.{table} (external_identity_id, {col}) VALUES (999, 999)"
            ))
            .await
            .unwrap_err();
        assert_eq!(orphan.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));

        let bad = client
            .batch_execute(&format!(
                "INSERT INTO public.{table} (external_identity_id, {col}) VALUES (1, 0)"
            ))
            .await
            .unwrap_err();
        assert_eq!(bad.code(), Some(&SqlState::CHECK_VIOLATION));
    }

    let dup = client
        .batch_execute(
            "INSERT INTO public.metron_issue_variants (external_identity_id, variant_metron_issue_id)
             VALUES (1, 200)",
        )
        .await
        .unwrap_err();
    assert_eq!(dup.code(), Some(&SqlState::UNIQUE_VIOLATION));

    client
        .batch_execute("DELETE FROM public.external_identities WHERE id = 1")
        .await
        .unwrap();
    for table in ["metron_issue_variants", "metron_issue_reprints"] {
        let row = client
            .query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
            .await
            .unwrap();
        assert_eq!(row.get::<_, i64>(0), 0);
    }

    drop(client);
    db.drop_database().await;
}
