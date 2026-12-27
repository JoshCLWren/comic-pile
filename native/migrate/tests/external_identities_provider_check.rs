#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Exercise the real #7915 migration with PostgreSQL, not a SQL string match.
#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use tokio_postgres::error::SqlState;

const MIGRATION: &str =
    include_str!("../migrations/U1798097805__external_identities_provider_check.sql");

#[tokio::test]
async fn accepts_only_the_listed_lower_case_providers() {
    let db = receipt_scratch::Scratch::create().await;
    let client = db.client().await;
    client
        .batch_execute(
            "CREATE TABLE public.external_identities (
                 id integer PRIMARY KEY, provider varchar(50) NOT NULL);
             INSERT INTO public.external_identities VALUES (1, 'comicvine'), (2, 'ComicVine');",
        )
        .await
        .unwrap();

    // The migration refuses incompatible historical data instead of rewriting it.
    let err = client.batch_execute(MIGRATION).await.unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::CHECK_VIOLATION));
    client
        .batch_execute("DELETE FROM public.external_identities WHERE id = 2")
        .await
        .unwrap();
    client.batch_execute(MIGRATION).await.unwrap();

    client
        .batch_execute(
            "INSERT INTO public.external_identities VALUES (3, 'comicvine'), (4, 'metron')",
        )
        .await
        .unwrap();
    for sql in [
        "INSERT INTO public.external_identities VALUES (5, 'gcd')",
        "INSERT INTO public.external_identities VALUES (5, 'Metron')",
        "INSERT INTO public.external_identities VALUES (5, 'ComicVine')",
        "INSERT INTO public.external_identities VALUES (5, 'comic_vine')",
        "UPDATE public.external_identities SET provider = 'typo' WHERE id = 1",
    ] {
        let err = client.batch_execute(sql).await.unwrap_err();
        assert_eq!(err.code(), Some(&SqlState::CHECK_VIOLATION), "{sql}");
        assert_eq!(
            err.as_db_error().unwrap().constraint(),
            Some("ck_external_identity_provider")
        );
    }
    drop(client);
    db.drop_database().await;
}
