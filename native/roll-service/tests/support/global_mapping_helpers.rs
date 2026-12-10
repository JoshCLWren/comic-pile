//! Shared DB setup and lookup helpers for the #6517 backfill tests.
#![allow(dead_code)]

use crate::snapshots::query_int;
use comicpile_roll_service::{config::Config, test_support, AppState};
use deadpool_postgres::Object;
use std::sync::Arc;

pub async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

pub async fn admin_connection() -> Object {
    let url = test_support::process_admin_url();
    let state = AppState::new(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            _ => None,
        })
        .unwrap(),
    )
    .unwrap();
    state.pool.get().await.unwrap()
}

pub async fn series_winner(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
) -> Option<String> {
    conn.query_opt(
        "SELECT ei.external_id::text FROM public.global_comicvine_series_mappings gm \
         JOIN public.external_identities ei ON ei.id = gm.external_identity_id \
         WHERE gm.edition_key = public.comicvine_series_edition_key($1, $2, $3)",
        &[&publisher, &title, &year],
    )
    .await
    .unwrap()
    .map(|row| row.get(0))
}

pub async fn issue_winner(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
    number: &str,
) -> Option<String> {
    conn.query_opt(
        "SELECT ei.external_id::text FROM public.global_comicvine_issue_mappings gim \
         JOIN public.external_identities ei ON ei.id = gim.external_identity_id \
         WHERE gim.edition_key = public.comicvine_issue_edition_key($1, $2, $3, $4)",
        &[&publisher, &title, &year, &number],
    )
    .await
    .unwrap()
    .map(|row| row.get(0))
}

pub async fn series_conflicts(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
) -> Vec<(String, String)> {
    conn.query(
        "SELECT cei.external_id::text, c.reason \
         FROM public.global_comicvine_mapping_conflicts c \
         JOIN public.external_identities cei ON cei.id = c.competing_external_identity_id \
         WHERE c.mapping_kind = 'series' \
           AND c.edition_key = public.comicvine_series_edition_key($1, $2, $3) \
         ORDER BY cei.external_id::text",
        &[&publisher, &title, &year],
    )
    .await
    .unwrap()
    .into_iter()
    .map(|row| (row.get(0), row.get(1)))
    .collect()
}

pub async fn issue_conflicts(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
    number: &str,
) -> Vec<(String, String)> {
    conn.query(
        "SELECT cei.external_id::text, c.reason \
         FROM public.global_comicvine_mapping_conflicts c \
         JOIN public.external_identities cei ON cei.id = c.competing_external_identity_id \
         WHERE c.mapping_kind = 'issue' \
           AND c.edition_key = public.comicvine_issue_edition_key($1, $2, $3, $4) \
         ORDER BY cei.external_id::text",
        &[&publisher, &title, &year, &number],
    )
    .await
    .unwrap()
    .into_iter()
    .map(|row| (row.get(0), row.get(1)))
    .collect()
}

pub async fn series_mapping_id(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
) -> Option<i32> {
    conn.query_opt(
        "SELECT id FROM public.global_comicvine_series_mappings \
         WHERE edition_key = public.comicvine_series_edition_key($1, $2, $3)",
        &[&publisher, &title, &year],
    )
    .await
    .unwrap()
    .map(|row| row.get(0))
}

pub async fn issue_mapping_id(
    conn: &Object,
    publisher: &str,
    title: &str,
    year: Option<i32>,
    number: &str,
) -> Option<i32> {
    conn.query_opt(
        "SELECT id FROM public.global_comicvine_issue_mappings \
         WHERE edition_key = public.comicvine_issue_edition_key($1, $2, $3, $4)",
        &[&publisher, &title, &year, &number],
    )
    .await
    .unwrap()
    .map(|row| row.get(0))
}

pub async fn thread_series_reference(conn: &Object, thread_id: i32) -> Option<i32> {
    conn.query_opt(
        "SELECT global_series_mapping_id FROM public.threads WHERE id = $1",
        &[&thread_id],
    )
    .await
    .unwrap()
    .and_then(|row| row.get::<_, Option<i32>>(0))
}

pub async fn issue_mapping_reference(conn: &Object, issue_id: i32) -> Option<i32> {
    conn.query_opt(
        "SELECT global_issue_mapping_id FROM public.issues WHERE id = $1",
        &[&issue_id],
    )
    .await
    .unwrap()
    .and_then(|row| row.get::<_, Option<i32>>(0))
}

pub async fn unaccounted_user_1_ids(conn: &Object) -> i64 {
    query_int(
        conn,
        "SELECT count(*) FROM public.global_comicvine_mapping_reconciliation_v \
         WHERE NOT all_user_1_confirmed_accounted_for",
    )
    .await
}
