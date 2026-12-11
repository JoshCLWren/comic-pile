//! DB-backed and unit tests for the explainable search endpoint.

use std::sync::Arc;

use axum::{extract::Query, http::StatusCode, Json};
use serde_json::json;

use super::explain::{
    candidate_score, categorize_evidence, explainable_search_series, ExplainableSearchQuery,
};
use crate::outbound::RecordingFakeOutbound;
use crate::{test_support, AppState};

#[test]
fn scores_are_not_rescaled_and_never_negative() {
    assert_eq!(candidate_score(0.73), 0.73);
    assert_eq!(candidate_score(0.05), 0.05);
    assert_eq!(candidate_score(-0.5), 0.0);
    assert_eq!(candidate_score(f64::NAN), 0.0);
}

#[test]
fn evidence_categories_cover_the_conflict_case() {
    assert_eq!(categorize_evidence("publisher differs: local=A provider=B"), "conflict");
    assert_eq!(categorize_evidence("confirmed sibling issue is in this volume"), "sibling_volume");
    assert_eq!(categorize_evidence("CBL/source volume hint matches"), "cbl_source");
    assert_eq!(categorize_evidence("known alias matches volume name"), "alias");
    assert_eq!(categorize_evidence("start year matches: 1993"), "publisher_year");
    assert_eq!(categorize_evidence("exact title match: Stormwatch"), "exact_title");
    assert_eq!(categorize_evidence("fuzzy title match 71%: Stormwatch"), "fuzzy_title");
}

struct ComicVineKeyGuard(Option<String>);

impl ComicVineKeyGuard {
    fn install() -> Self {
        let previous = std::env::var("COMICVINE_API_KEY").ok();
        std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
        Self(previous)
    }
}

impl Drop for ComicVineKeyGuard {
    fn drop(&mut self) {
        match &self.0 {
            Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
            None => std::env::remove_var("COMICVINE_API_KEY"),
        }
    }
}

async fn fixture_state() -> (
    Arc<AppState>,
    Arc<RecordingFakeOutbound>,
    tokio_postgres::Client,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let fake = Arc::new(RecordingFakeOutbound::new());
    let config = crate::config::Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("test-secret".to_owned()),
        "RUST_ROLL_POOL_SIZE" => Some("2".to_owned()),
        _ => None,
    })
    .expect("test config");
    let state = Arc::new(
        AppState::with_outbound(config, fake.clone()).expect("state with fake outbound"),
    );
    let guard = test_support::reset_for_test(&state).await;
    let admin = test_support::required_test_admin_url().clone();
    let (client, connection) = tokio_postgres::connect(&admin, tokio_postgres::NoTls)
        .await
        .expect("seed connection");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    (state, fake, client, guard)
}

const SEED_SQL: &str = r#"
INSERT INTO users (id, username) VALUES (1, 'reader-1');
INSERT INTO threads (id, user_id, title, issues_remaining, status, queue_position)
VALUES (10, 1, 'Stormwatch', 2, 'active', 1),
       (11, 1, 'Neighbor Thread', 1, 'active', 2);
INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
VALUES (101, 10, '1', 'unread', now(), 1),
       (102, 10, '2', 'unread', now(), 2),
       (201, 11, '1', 'unread', now(), 1);
INSERT INTO external_identities
  (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
VALUES
  (1001, 'comicvine', 'series', '777',
   '{"name":"Stormwatch","publisher":{"name":"Wildstorm"},"start_year":1993}'::json,
   now(), now()),
  (1002, 'comicvine', 'issue', '4000-999001',
   '{"volume":{"id":777,"name":"Stormwatch"}}'::json, now(), now()),
  (1003, 'comicvine', 'series', '888', '{}'::json, now(), now());
INSERT INTO thread_external_series_mappings
  (thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
VALUES (10, 1001, 'confirmed', 'user_confirmed', 1.0, now(), now());
INSERT INTO issue_external_identity_mappings
  (issue_id, external_identity_id, status, evidence_source, confidence, evidence_json, created_at, updated_at)
VALUES (201, 1002, 'confirmed', 'user_confirmed', 1.0, '{}'::json, now(), now());
INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
VALUES (1, 'test/repo', 'abc123', now(), now(), now());
INSERT INTO cbl_source_lists
  (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
VALUES (1, 1, 'teams/stormwatch.yaml', 'Stormwatch', 12, 'hash', 'rev', true, now(), now());
INSERT INTO cbl_source_entries
  (id, list_id, position, series_name, issue_number, volume_year, publication_year,
   external_series_identity_id, created_at)
VALUES (1, 1, 1, 'Stormwatch', '1', 1993, 1993, 1003, now());
"#;

const SEARCH_PAGE: &str = r#"{
  "number_of_total_results": 3,
  "results": [
    {"id": 777, "name": "Stormwatch", "publisher": {"name": "Wildstorm"},
     "start_year": 1993, "count_of_issues": 12,
     "site_detail_url": "https://comicvine.gamespot.com/stormwatch/4050-777/",
     "image": {"medium_url": "https://img/777.jpg"},
     "aliases": ["The New Stormwatch"]},
    {"id": 888, "name": "Stormwatch Refound", "publisher": {"name": "Wildstorm"},
     "start_year": 2017, "count_of_issues": 40,
     "site_detail_url": null, "image": null, "aliases": []},
    {"id": 999, "name": "Unrelated Anthology", "publisher": {"name": "Other"},
     "start_year": 2001, "count_of_issues": 3,
     "site_detail_url": null, "image": null, "aliases": []}
  ]
}"#;

fn query(thread_id: Option<i32>, origin_issue_id: Option<i32>) -> Result<Query<ExplainableSearchQuery>, axum::extract::rejection::QueryRejection> {
    Ok(Query(ExplainableSearchQuery {
        q: "Stormwatch".to_string(),
        limit: 10,
        offset: 0,
        thread_id,
        origin_issue_id,
    }))
}

fn candidate<'a>(
    body: &'a serde_json::Value,
    id: i64,
) -> &'a serde_json::Value {
    body["candidates"]
        .as_array()
        .expect("candidates array")
        .iter()
        .find(|c| c["comicvine_volume_id"].as_i64() == Some(id))
        .unwrap_or_else(|| panic!("candidate {id} missing from {body}"))
}

#[tokio::test]
async fn thread_context_ranks_with_sibling_and_cbl_evidence() {
    let _key = ComicVineKeyGuard::install();
    let (state, fake, client, _guard) = fixture_state().await;
    client.batch_execute(SEED_SQL).await.expect("seed fixture");
    fake.push_ok(StatusCode::OK, Default::default(), SEARCH_PAGE.as_bytes().into());

    let response = explainable_search_series(
        axum::extract::State(state.clone()),
        crate::auth::AuthenticatedUser::for_test(1),
        query(Some(10), None),
    )
    .await
    .expect("explainable search");
    let Json(body) = response;
    assert_eq!(body.used_thread_context, true);
    assert_eq!(body.reason, None);
    assert_eq!(body.next_steps, Vec::<String>::new());
    assert_eq!(body.summary.unresolved, 0);

    // The sibling-confirmed volume leads and carries sibling evidence plus
    // volume-level fields from the provider row.
    let top = &body.candidates[0];
    assert_eq!(top.comicvine_volume_id, 777);
    assert!(top.score > 0.4, "sibling candidate score must not be rescaled: {}", top.score);
    assert_eq!(top.issue_count, Some(12));
    assert_eq!(
        top.image_url.as_deref(),
        Some("https://img/777.jpg")
    );
    let evidence_types: Vec<&str> = top.evidence.iter().map(|e| e.evidence_type.as_str()).collect();
    assert!(evidence_types.contains(&"sibling_volume"), "{evidence_types:?}");
    assert!(evidence_types.contains(&"exact_title"), "{evidence_types:?}");

    // The CBL-hint-only volume surfaces with cbl_source evidence.
    let cbl = candidate(&serde_json::to_value(&body).expect("serialize"), 888);
    let cbl_evidence: Vec<&str> = cbl["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["evidence_type"].as_str().unwrap())
        .collect();
    assert!(cbl_evidence.contains(&"cbl_source"), "{cbl_evidence:?}");
}

#[tokio::test]
async fn empty_provider_results_explain_the_non_match() {
    let _key = ComicVineKeyGuard::install();
    let (state, fake, client, _guard) = fixture_state().await;
    client.batch_execute(SEED_SQL).await.expect("seed fixture");
    fake.push_ok(
        StatusCode::OK,
        Default::default(),
        br#"{"number_of_total_results": 0, "results": []}"#.to_vec().into(),
    );

    let response = explainable_search_series(
        axum::extract::State(state.clone()),
        crate::auth::AuthenticatedUser::for_test(1),
        query(Some(10), None),
    )
    .await
    .expect("explainable search");
    let Json(body) = response;
    assert!(body.candidates.is_empty());
    assert_eq!(body.summary.unresolved, 1);
    assert!(body.reason.is_some());
    assert!(!body.next_steps.is_empty());
    assert!(body.used_thread_context);
}

#[tokio::test]
async fn search_without_thread_context_skips_evidence() {
    let _key = ComicVineKeyGuard::install();
    let (state, fake, _client, _guard) = fixture_state().await;
    fake.push_ok(StatusCode::OK, Default::default(), SEARCH_PAGE.as_bytes().into());

    let response = explainable_search_series(
        axum::extract::State(state.clone()),
        crate::auth::AuthenticatedUser::for_test(1),
        query(None, None),
    )
    .await
    .expect("explainable search");
    let Json(body) = response;
    assert!(!body.used_thread_context);
    assert!(body.candidates.iter().all(|c| c.score == 0.0 && c.evidence.is_empty()));
    assert_eq!(body.candidates.len(), 3);
}

#[tokio::test]
async fn origin_issue_scopes_the_thread_context() {
    let _key = ComicVineKeyGuard::install();
    let (state, fake, client, _guard) = fixture_state().await;
    client.batch_execute(SEED_SQL).await.expect("seed fixture");
    fake.push_ok(StatusCode::OK, Default::default(), SEARCH_PAGE.as_bytes().into());

    let response = explainable_search_series(
        axum::extract::State(state.clone()),
        crate::auth::AuthenticatedUser::for_test(1),
        query(None, Some(102)),
    )
    .await
    .expect("explainable search");
    let Json(body) = response;
    assert!(body.used_thread_context);
    let top = &body.candidates[0];
    assert_eq!(top.comicvine_volume_id, 777);
}
