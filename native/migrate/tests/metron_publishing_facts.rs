#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Verify the actual #7806 additive migration: separate provider ownership,
//! real leading-index foreign keys, and survival of ComicVine normalization.
#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;
use tokio_postgres::error::SqlState;

const MIGRATION: &str = include_str!("../migrations/U1798053197__metron_publishing_facts.sql");
const TYPED: &str = include_str!("../migrations/U1797819713__comicvine_typed_tables.sql");
const NORMALIZE: &str =
    include_str!("../migrations/U1797860157__comicvine_normalize_and_backfill.sql");

#[tokio::test]
async fn metron_facts_survive_comicvine_refresh_and_require_existing_identities() {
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
    client.batch_execute(MIGRATION).await.unwrap();
    client.batch_execute(
        r#"INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json)
           VALUES (1, 'comicvine', 'issue', '4000-10', '{"store_date":"2020-01-01"}'),
                  (2, 'comicvine', 'series', '4050-20', '{}');
           INSERT INTO public.metron_issue_facts
             (external_identity_id, metron_issue_key, price, page_count, upc, sku, store_date)
           VALUES (1, 100, 3.99, 28, '001234567890', '0042', '2020-01-02');
           INSERT INTO public.metron_series_facts (external_identity_id, metron_series_key, series_type)
           VALUES (2, 200, 'Ongoing Series');
           UPDATE public.external_identities SET metadata_json='{"store_date":"2020-01-03"}'
           WHERE id=1;"#
    ).await.unwrap();
    let row = client.query_one(
        "SELECT c.store_date::text, m.store_date::text, m.price::text, m.page_count, m.upc, m.sku
         FROM public.comicvine_issues c JOIN public.metron_issue_facts m USING (external_identity_id)
         WHERE c.comicvine_id=10", &[]
    ).await.unwrap();
    assert_eq!(row.get::<_, String>(0), "2020-01-03");
    assert_eq!(row.get::<_, String>(1), "2020-01-02");
    assert_eq!(row.get::<_, String>(2), "3.99");
    assert_eq!(row.get::<_, i32>(3), 28);
    assert_eq!(row.get::<_, String>(4), "001234567890");
    assert_eq!(row.get::<_, String>(5), "0042");
    for table in ["metron_issue_facts", "metron_series_facts"] {
        let remote_key = if table == "metron_issue_facts" {
            "metron_issue_key"
        } else {
            "metron_series_key"
        };
        let err = client
            .batch_execute(&format!(
                "INSERT INTO public.{table} (external_identity_id, {remote_key}) VALUES (999, 999)"
            ))
            .await
            .unwrap_err();
        assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));
    }
    client
        .batch_execute("DELETE FROM public.external_identities WHERE id IN (1,2)")
        .await
        .unwrap();
    for table in ["metron_issue_facts", "metron_series_facts"] {
        let row = client
            .query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
            .await
            .unwrap();
        assert_eq!(row.get::<_, i64>(0), 0);
    }
    drop(client);
    db.drop_database().await;
}
