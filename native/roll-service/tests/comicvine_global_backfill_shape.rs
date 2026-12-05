#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Backfill alias-shape regression for the V12 global mapping migration
//! (#6201). ComicVine payloads spell the run year `start_year` and the
//! publisher as `{ "name": ... }`; the migration must read those shapes or no
//! shared alias is ever minted from real data. Requires
//! `RUST_ROLL_TEST_DATABASE_URL`.

use comicpile_roll_service::{
    comicvine_v2::global_mappings::{alias_key, resolve_by_alias, Scope},
    db, test_support, AppState,
};

async fn state() -> (
    std::sync::Arc<AppState>,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let state = test_support::test_state(3)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

#[tokio::test]
async fn backfill_reads_start_year_and_nested_publisher() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (1, 'owner', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'series', '9', \
                     '{\"name\":\"Saga\",\"start_year\":\"2012\",\"publisher\":{\"name\":\"Image\"}}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 1, 'Saga', 1, 1, 'active', now(), false, false); \
             INSERT INTO thread_external_series_mappings \
                (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) \
             VALUES (30, 10, 100, 'confirmed', 'owner', now(), now());",
        )
        .await
        .unwrap();
    conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
        .await
        .unwrap();
    let tx = conn.transaction().await.unwrap();
    let alias = alias_key(Scope::Series, "Saga", Some("2012"), Some("Image"), None);
    let resolved = resolve_by_alias(&tx, Scope::Series, &alias)
        .await
        .unwrap()
        .expect("provider-shaped edition metadata must backfill the alias");
    assert_eq!(resolved.external_identity_id, 100);
    tx.commit().await.unwrap();
}
