//! Same-path native Rust handlers for the in-scope issue-identity / CBL
//! adoption operations migrated for #4843.
//!
//! This module serves the browser-called operations routed to the native
//! roll service for this family, including CBL source discovery, comparison,
//! reading-list candidates, adoption planning, and adoption commits, while
//! preserving the existing Python wire contracts and same-path ingress.
//!
//! API version is not implementation language; see AGENTS.md.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tracing::instrument;

use crate::cbl_sources_v2::loaders::{load_cbl_comicvine_occurrences, load_cbl_source_detail};
use crate::{auth::AuthenticatedUser, db::checkout, ApiError, AppState};

// Public projection constants mirror `app.services.cbl_source_public` and the
// existing native `cbl_catalog` module. The local mirror path must never reach
// a browser response.
const MIRROR_NAME: &str = "CBL-ReadingLists";
const MIRROR_PATH_MARKER: &str = "/CBL-ReadingLists";
const PUBLIC_REPOSITORY: &str = "JoshCLWren/CBL-ReadingLists";
const PUBLIC_REPOSITORY_FALLBACK: &str = "CBL source";

/// Python `Query(max_length=200)` for the discovery search term.
const MAX_SEARCH_LENGTH: usize = 200;
/// Python `Query(ge=1, le=100)` for the discovery list limit.
const MAX_DISCOVERY_LIMIT: i64 = 100;
/// Python `Query(ge=1, le=2000)` for the source-list entry limit.
pub(crate) const MAX_ENTRIES_LIMIT: i64 = 2000;
/// Python `Query(ge=1, le=200)` for Comic Vine occurrence limits.
const MAX_OCCURRENCE_LIMIT: i64 = 200;
/// Python `Path(max_length=100)` for the Comic Vine issue ID.
const MAX_COMICVINE_ID_LENGTH: usize = 100;
use serde_json::Value as JsonValue;
use std::collections::{HashMap, HashSet};

mod wire;
mod validation;
mod public_projection;
mod discovery;
mod comparison;
mod occurrence_diff;
mod comparison_compute;
mod adoption_preview;
mod sha256;
mod adoption_plan;
mod collection_guard;
mod db_exec;
mod guard_state;
mod plan_entries;
mod title_match;
mod commit_request;
mod commit_tx;
mod reconcile;
mod fallback_batched;
mod reconcile_impl;
mod owned_fallback;

pub use self::wire::*;
pub use self::validation::*;
pub(crate) use self::public_projection::*;
pub use self::discovery::*;
pub use self::comparison::*;
pub(crate) use self::occurrence_diff::*;
pub(crate) use self::comparison_compute::*;
pub use self::adoption_preview::*;
pub(crate) use self::sha256::*;
pub use self::adoption_plan::*;
use self::collection_guard::*;
pub(crate) use self::db_exec::*;
use self::guard_state::*;
use self::plan_entries::*;
pub use self::title_match::*;
pub use self::commit_request::*;
use self::commit_tx::*;
pub use self::reconcile::*;
pub use self::fallback_batched::*;
use self::reconcile_impl::*;
pub use self::owned_fallback::*;

mod adoption_provenance;
mod batch;
use batch::materialize_adoption_entries_tx;

fn guard_fact_for_thread(
    entry: &serde_json::Map<String, JsonValue>,
    thread_id: i32,
) -> serde_json::Map<String, JsonValue> {
    let mut fact = entry.clone();
    fact.insert("thread_id".into(), JsonValue::Number(thread_id.into()));
    fact
}

/// Mounts the three CBL source reads from their annotated handlers, so the
/// served route and the published same-path contract are one declaration
/// (#6761). The v2 adoption commit registers from its handler in
/// `issue_cover::contract_routes`.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(discovery::discover_cbl_source_lists))
        .routes(utoipa_axum::routes!(discovery::get_cbl_source_list))
        .routes(utoipa_axum::routes!(discovery::find_cbl_sources_by_comicvine_issue))
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn uncertain_adoption_commit_uses_frozen_recovery_not_confirmed_failure() {
        for state in [None, Some("40003"), Some("08007"), Some("57P01")] {
            let (status, Json(body)) = map_commit_error(adoption_commit_failure(state));
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{state:?}");
            assert_eq!(body["error"]["code"], "database_unavailable");
        }
        let (status, Json(body)) = map_commit_error(adoption_commit_failure(Some("23505")));
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body["detail"]["code"], "adoption_unexpected_error");
        assert!(!body.to_string().contains("was not changed"));
    }

    #[test]
    fn cbl_source_reads_are_registered_from_their_handlers() {
        let doc = serde_json::to_value(contract_routes().into_openapi()).expect("contract json");
        let paths = doc["paths"].as_object().expect("paths");
        let mut found: Vec<(&str, &str)> = Vec::new();
        for (path, item) in paths {
            let op = &item["get"];
            assert_eq!(
                op["security"],
                json!([{"HTTPBearer": []}]),
                "{path} security"
            );
            assert!(
                op["responses"]["200"].is_object(),
                "{path} has no 200 response"
            );
            found.push((
                path.as_str(),
                op["operationId"].as_str().expect("operationId"),
            ));
        }
        found.sort();
        assert_eq!(
            found,
            [
                (
                    "/api/v1/issue-identity/cbl-sources",
                    "discover_cbl_source_lists"
                ),
                (
                    "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/{comicvine_issue_id}",
                    "find_cbl_sources_by_comicvine_issue",
                ),
                (
                    "/api/v1/issue-identity/cbl-sources/{list_id}",
                    "get_cbl_source_list"
                ),
            ]
        );
    }
}

#[cfg(test)]
mod guard_db_tests {
    use super::*;
    use crate::{db, test_support};
    use serde_json::json;

    /// Synthetic two-reader fixture: reader A owns one catalog-only issue and
    /// one confirmed-mapping issue; reader B owns a catalog-only issue reusing
    /// the same catalog identity. Only reader A has a volume exclusion.
    async fn fixture() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("fixture connection");
        conn.batch_execute(
            r#"
            INSERT INTO users (id, username, created_at) VALUES
                (9101, 'guard-a', NOW()), (9102, 'guard-b', NOW());
            INSERT INTO external_identities
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES
                (8001, 'comicvine', 'series', '4050-1000', '{}'::json, NOW(), NOW()),
                (8101, 'comicvine', 'issue', '4000-1', '{}'::json, NOW(), NOW()),
                (8201, 'comicvine', 'issue', '4000-2', '{"volume_id": "2000"}'::json, NOW(), NOW()),
                (8202, 'comicvine', 'series', '4000-2000', '{}'::json, NOW(), NOW());
            INSERT INTO catalog_series (id, canonical_external_identity_id, created_at, updated_at)
            VALUES (1001, 8001, NOW(), NOW());
            INSERT INTO catalog_issues
                (id, canonical_external_identity_id, catalog_series_id, created_at, updated_at)
            VALUES (9001, 8101, 1001, NOW(), NOW());
            INSERT INTO threads
                (id, user_id, title, issues_remaining, queue_position, status,
                 created_at, catalog_series_id)
            VALUES
                (9201, 9101, 'A catalog thread', 1, 1, 'active', NOW(), 1001),
                (9202, 9101, 'A confirmed thread', 1, 2, 'active', NOW(), NULL),
                (9401, 9102, 'B catalog thread', 1, 1, 'active', NOW(), 1001);
            INSERT INTO issues
                (id, thread_id, issue_number, status, created_at, position, catalog_issue_id)
            VALUES
                (9301, 9201, '1', 'unread', NOW(), 1, 9001),
                (9302, 9202, '1', 'unread', NOW(), 1, NULL),
                (9501, 9401, '1', 'unread', NOW(), 1, 9001);
            INSERT INTO thread_external_series_mappings
                (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
            VALUES (9601, 9202, 8001, 'confirmed', 'test', NOW(), NOW());
            INSERT INTO issue_external_identity_mappings
                (id, issue_id, external_identity_id, status, evidence_source, 
                 created_at, updated_at)
            VALUES (9602, 9302, 8001, 'confirmed', 'test', NOW(), NOW());
            INSERT INTO collection_exclusions
                (id, user_id, provider, external_volume_id, created_at)
            VALUES (9701, 9101, 'comicvine', '4050-1000', NOW());
            "#,
        )
        .await
        .expect("seed guard fixture");
        drop(conn);
        (state, guard)
    }

    fn fact(issue_id: Option<i32>, thread_id: Option<i32>) -> serde_json::Map<String, JsonValue> {
        let mut fact = serde_json::Map::new();
        if let Some(id) = issue_id {
            fact.insert("resolved_issue_id".into(), json!(id));
        }
        if let Some(id) = thread_id {
            fact.insert("thread_id".into(), json!(id));
        }
        fact
    }

    #[tokio::test]
    async fn guard_state_preserves_confirmed_catalog_and_cross_reader_evidence() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("guard connection");
        let tx = conn
            .build_transaction()
            .read_only(true)
            .start()
            .await
            .expect("guard transaction");

        // Confirmed issue mapping: series entity_type yields a volume key.
        let confirmed = vec![fact(Some(9302), None)];
        let confirmed_state = load_collection_guard_state(&tx, 9101, &confirmed)
            .await
            .expect("confirmed guard state");
        assert!(confirmed_state
            .issue_volumes
            .get(&9302)
            .is_some_and(|v| v.contains(&("comicvine".to_string(), "1000".to_string()))));
        assert_eq!(
            guard_check(&confirmed_state, &confirmed[0]).map(|(reason, _)| reason),
            Some("collection_volume_excluded".to_string())
        );

        // Catalog-only issue: no confirmed mapping, canonical identity survives.
        let catalog_only = vec![fact(Some(9301), None)];
        let catalog_state = load_collection_guard_state(&tx, 9101, &catalog_only)
            .await
            .expect("catalog guard state");
        assert!(catalog_state
            .issue_volumes
            .get(&9301)
            .is_some_and(|v| v.contains(&("comicvine".to_string(), "1000".to_string()))));
        assert_eq!(
            guard_check(&catalog_state, &catalog_only[0]).map(|(reason, _)| reason),
            Some("collection_volume_excluded".to_string())
        );

        // Missing mapping fails closed for review instead of silently allowing.
        let missing = vec![fact(Some(9999), None)];
        let missing_state = load_collection_guard_state(&tx, 9101, &missing)
            .await
            .expect("missing guard state");
        assert!(missing_state.issue_volumes.is_empty());
        assert_eq!(
            guard_check(&missing_state, &missing[0]).map(|(reason, _)| reason),
            Some("collection_identity_requires_review".to_string())
        );

        // Catalog-only thread identity (not an issue-level fact).
        let thread = vec![fact(None, Some(9201))];
        let thread_state = load_collection_guard_state(&tx, 9101, &thread)
            .await
            .expect("thread guard state");
        assert!(thread_state
            .thread_identities
            .get(&9201)
            .is_some_and(|v| v.contains(&("comicvine".to_string(), "1000".to_string()))));
        assert_eq!(
            guard_check(&thread_state, &thread[0]).map(|(reason, _)| reason),
            Some("collection_volume_excluded".to_string())
        );

        // Cross-reader isolation: reader B uses the same catalog issue but A's
        // volume exclusion must not apply to B's fact.
        let other = vec![fact(Some(9501), Some(9401))];
        let other_state = load_collection_guard_state(&tx, 9102, &other)
            .await
            .expect("other reader guard state");
        assert!(
            guard_check(&other_state, &other[0]).is_none(),
            "foreign exclusion leaked"
        );

        tx.rollback().await.expect("rollback guard transaction");
    }

    /// #7917: the guard reads volume hints from the typed ComicVine tables,
    /// not from `external_identities.metadata_json`. Identity 8201's metadata
    /// hints at volume `2000` (bare digits), but its typed rows place it in
    /// volume 2000 whose external spelling is `4000-2000`. Bare digits would
    /// normalize to `2000` and miss a `4000-2000` exclusion spelling, so the
    /// guard volume set must match the typed volume spelling.
    #[tokio::test]
    async fn guard_volume_hint_comes_from_typed_comicvine_tables() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("guard connection");
        let tx = conn
            .build_transaction()
            .read_only(true)
            .start()
            .await
            .expect("guard transaction");

        let fact = json!({
            "external_issue_identity_id": 8201
        })
        .as_object()
        .expect("object")
        .clone();
        let typed = vec![fact];
        let typed_state = load_collection_guard_state(&tx, 9101, &typed)
            .await
            .expect("typed guard state");
        assert!(typed_state
            .identity_volumes
            .get(&8201)
            .is_some_and(|v| v.contains(&("comicvine".to_string(), "4000-2000".to_string()))));
        assert!(
            typed_state
                .identity_volumes
                .get(&8201)
                .is_some_and(|v| !v.contains(&("comicvine".to_string(), "2000".to_string()))),
            "bare-digit metadata hint must not override the typed volume spelling"
        );

        tx.rollback().await.expect("rollback");
    }

    /// Counts `DbExec` statements so the rehearsal can prove the guard loader
    /// is bounded: more facts must not mean more round trips.
    struct CountingExec<'a> {
        inner: &'a tokio_postgres::Transaction<'a>,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl<'a> CountingExec<'a> {
        fn new(inner: &'a tokio_postgres::Transaction<'a>) -> Self {
            Self {
                inner,
                calls: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn count(&self) -> usize {
            self.calls.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl DbExec for CountingExec<'_> {
        async fn run_query(
            &self,
            sql: &str,
            params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
        ) -> Result<Vec<tokio_postgres::Row>, tokio_postgres::Error> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.query(sql, params).await
        }

        async fn run_query_opt(
            &self,
            sql: &str,
            params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
        ) -> Result<Option<tokio_postgres::Row>, tokio_postgres::Error> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.query_opt(sql, params).await
        }

        async fn run_query_one(
            &self,
            sql: &str,
            params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
        ) -> Result<tokio_postgres::Row, tokio_postgres::Error> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.query_one(sql, params).await
        }

        async fn run_execute(
            &self,
            sql: &str,
            params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
        ) -> Result<u64, tokio_postgres::Error> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.execute(sql, params).await
        }
    }

    #[tokio::test]
    async fn adoption_materialization_round_trips_and_rollback() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("connection");
        for size in [234_i32, 500, 1000, 2000] {
            let tx = conn.transaction().await.expect("transaction");
            crate::queue::lock_queue(&tx, 9102)
                .await
                .expect("reader lock");
            tx.execute(
                "INSERT INTO external_identities
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
                SELECT 10000+n, 'comicvine', 'issue', n::text, '{}'::json, NOW(), NOW()
                FROM generate_series(1,$1::int) n",
                &[&size],
            )
            .await
            .expect("seed issue identities");
            tx.execute(
                "INSERT INTO global_comicvine_issue_mappings
                 (identity_key, external_identity_id, edition_key, series_mapping_id,
                  publisher_key, volume_key, issue_number_key, status, provenance_source,
                  created_at, updated_at)
                 VALUES ('identity:comicvine:issue:1', 10001,
                         'issue-edition:comicvine:1', NULL, '', '', '1',
                         'confirmed', 'test', NOW(), NOW())",
                &[],
            )
            .await
            .expect("seed reusable global identity");
            let planned: Vec<_> = (1..=size)
                .map(|n| {
                    json!({
                        "cbl_position":n, "series_name":format!("Series {}",n%17),
                        "adoption_decision":"would_create_missing",
                        "issue_number":n.to_string(), "comicvine_issue_id":n.to_string(),
                        "external_issue_identity_id":10000+n
                    })
                    .as_object()
                    .expect("entry")
                    .clone()
                })
                .collect();
            let counted = CountingExec::new(&tx);
            let result = materialize_adoption_entries_tx(
                &counted,
                &AdoptionMaterializeCtx {
                    user_id: 9102,
                    planned: &planned,
                    series_overrides: &Default::default(),
                    previous_source_issue_ids: &[],
                },
            )
            .await
            .unwrap_or_else(|_| panic!("failed to materialize {size} entries"));
            assert_eq!(result.created_positions.len(), size as usize);
            let reused_row = tx
                .query_one(
                    "SELECT i.global_issue_mapping_id, g.id
                     FROM issues i
                     JOIN global_comicvine_issue_mappings g
                       ON g.identity_key = 'identity:comicvine:issue:1'
                     WHERE i.id = $1",
                    &[&result.adopted_issue_ids[0]],
                )
                .await
                .expect("read reused global pointer");
            let reused_pointer: Option<i32> = reused_row.get(0);
            let canonical_id: i32 = reused_row.get(1);
            assert_eq!(
                reused_pointer,
                Some(canonical_id),
                "bulk adoption must reuse the exact confirmed global identity"
            );
            assert!(
                counted.count() <= ADOPTION_MATERIALIZE_MAX_STATEMENTS,
                "{size} entries took {} statements",
                counted.count()
            );
            let count: i64 = tx
                .query_one(
                    "SELECT count(*) FROM threads WHERE user_id=9102 AND title LIKE 'Series %'",
                    &[],
                )
                .await
                .expect("verify actual generated names")
                .get(0);
            assert_eq!(count, 17);
            tx.rollback().await.expect("rollback");
            let count: i64 = conn
                .query_one("SELECT count(*) FROM threads WHERE user_id=9102 AND (title LIKE 'Series %' OR title LIKE 'CBL: Series %')", &[])
                .await.expect("verify rollback").get(0);
            assert_eq!(count, 0);
        }
    }

    #[tokio::test]
    async fn adoption_titles_are_source_neutral_and_keep_identity_and_owners() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("connection");
        let tx = conn.transaction().await.expect("transaction");
        crate::queue::lock_queue(&tx, 9102)
            .await
            .expect("reader lock");
        tx.batch_execute(
            "INSERT INTO external_identities
                (id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
             SELECT n,'comicvine',CASE WHEN n<22000 THEN 'series' ELSE 'issue' END,n::text,'{}'::json,NOW(),NOW()
             FROM unnest(ARRAY[21001,21002,21003,21004,21005,22001,22002,22003,22004,22005,22006,22007,22008,22009]) n;
             INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,created_at)
             VALUES
               (9820,9102,'Green Lantern: Rebirth (2004)',0,11,'active',NOW()),
               (9821,9102,'Green Lantern: Rebirth (2004) (run 2)',0,12,'active',NOW()),
               (9822,9101,'Green Lantern: Rebirth (2004) (run 3)',0,13,'active',NOW()),
               (9823,9102,'CBL: Legacy Import',0,14,'active',NOW()),
               (9824,9102,'Unknown Volume',0,15,'active',NOW())",
        ).await.expect("seed ordinary, prior run, foreign and historic titles");
        let long_name = "é".repeat(230);
        let entry =
            |pos: i32, name: &str, year: Option<i32>, ext: Option<i32>, num: i32, eid: i32| {
                json!({
                    "cbl_position":pos, "series_name":name, "volume_year":year,
                    "adoption_decision":"would_create_missing", "issue_number":num.to_string(),
                    "external_series_identity_id":ext, "comicvine_issue_id":eid.to_string(),
                    "external_issue_identity_id":eid
                })
                .as_object()
                .expect("entry")
                .clone()
            };
        let planned = [
            entry(
                1,
                "Green Lantern: Rebirth",
                Some(2004),
                Some(21001),
                1,
                22001,
            ),
            entry(
                2,
                "Green Lantern: Rebirth",
                Some(2004),
                Some(21002),
                1,
                22002,
            ),
            entry(3, &long_name, Some(2004), Some(21003), 1, 22003),
            entry(4, &long_name, Some(2004), Some(21004), 1, 22004),
            entry(5, "CBL: Unknown Year", None, Some(21005), 1, 22005),
            entry(6, "Legacy Import", None, None, 1, 22006),
            entry(7, "Unknown Volume", None, None, 1, 22008),
            {
                let mut unknown = entry(8, "Unverified import", None, None, 1, 0);
                unknown.remove("external_issue_identity_id");
                unknown.remove("comicvine_issue_id");
                unknown
            },
        ];
        let series_overrides = Default::default();
        let context = AdoptionMaterializeCtx {
            user_id: 9102,
            planned: &planned,
            series_overrides: &series_overrides,
            previous_source_issue_ids: &[],
        };
        let result = materialize_adoption_entries_tx(&tx, &context)
            .await
            .unwrap_or_else(|_| panic!("failed to materialize initial adoption"));
        assert_eq!(result.created_positions, vec![1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(result.excluded_positions.is_empty() && result.unresolved_positions.is_empty());
        let ordered = tx
            .query(
                "SELECT t.id,t.title FROM unnest($1::int[]) WITH ORDINALITY u(id,pos)
             JOIN issues i ON i.id=u.id JOIN threads t ON t.id=i.thread_id ORDER BY u.pos",
                &[&result.adopted_issue_ids],
            )
            .await
            .expect("ordered materialization");
        let titles: Vec<String> = ordered.iter().map(|r| r.get(1)).collect();
        assert_eq!(
            titles,
            vec![
                "Green Lantern: Rebirth (2004) (run 3)".into(),
                "Green Lantern: Rebirth (2004) (run 4)".into(),
                format!("{} (2004)", "é".repeat(193)),
                format!("{} (2004) (run 2)", "é".repeat(185)),
                "Unknown Year".into(),
                "CBL: Legacy Import".into(),
                "Unknown Volume (run 2)".into(),
                "Unverified import".into(),
            ]
        );
        assert_eq!(
            ordered[5].get::<_, i32>(0),
            9823,
            "reuse the historic thread without renaming"
        );
        let renamed_id: i32 = ordered[0].get(0);
        tx.execute(
            "UPDATE threads SET title='My own title' WHERE id=$1",
            &[&renamed_id],
        )
        .await
        .expect("reader rename");
        let followup = [
            entry(
                1,
                "Green Lantern: Rebirth",
                Some(2004),
                Some(21001),
                2,
                22007,
            ),
            entry(2, "Unknown Volume", None, None, 2, 22009),
            {
                let mut unknown = entry(3, "Unverified import", None, None, 2, 0);
                unknown.remove("external_issue_identity_id");
                unknown.remove("comicvine_issue_id");
                unknown
            },
        ];
        let context = AdoptionMaterializeCtx {
            user_id: 9102,
            planned: &followup,
            series_overrides: &series_overrides,
            previous_source_issue_ids: &result.adopted_issue_ids,
        };
        let second = materialize_adoption_entries_tx(&tx, &context)
            .await
            .unwrap_or_else(|_| panic!("failed to materialize another issue in the mapped volume"));
        assert_eq!(second.created_positions, vec![1, 2, 3]);
        let reused_unmapped = tx
            .query_one(
                "SELECT thread_id FROM issues WHERE id=$1",
                &[&second.adopted_issue_ids[1]],
            )
            .await
            .expect("unmapped followup")
            .get::<_, i32>(0);
        assert_eq!(
            reused_unmapped,
            ordered[6].get::<_, i32>(0),
            "reuse the same imported run, not an unrelated ordinary title"
        );
        let reused_same_source = tx
            .query_one(
                "SELECT thread_id FROM issues WHERE id=$1",
                &[&second.adopted_issue_ids[2]],
            )
            .await
            .expect("same-source followup without a ComicVine issue")
            .get::<_, i32>(0);
        assert_eq!(reused_same_source, ordered[7].get::<_, i32>(0));
        let row = tx.query_one(
            "SELECT t.id,t.title,m.evidence_source FROM issues i JOIN threads t ON t.id=i.thread_id
             JOIN thread_external_series_mappings m ON m.thread_id=t.id AND m.external_identity_id=21001
             WHERE i.id=$1", &[&second.adopted_issue_ids[0]],
        ).await.expect("mapped volume preserved");
        assert_eq!(row.get::<_, i32>(0), renamed_id);
        assert_eq!(row.get::<_, String>(1), "My own title");
        assert_eq!(row.get::<_, String>(2), "cbl_adoption_commit");
        tx.rollback().await.expect("rollback");
    }

    /// #7109: reconciling a whole source list must cost a bounded number of
    /// statements that does not grow with the entry count — the reported
    /// 234-entry Green Lantern adoption died at the 10 s ingress deadline
    /// with no receipt, so the commit path may not fan out per entry. The
    /// same bound is asserted at 234 and 2000 entries, with an unrelated
    /// slice of the reader's library present so fallback-index size cannot
    /// reintroduce per-row work either.
    #[tokio::test]
    async fn adoption_reconcile_round_trips_stay_bounded_7109() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("connection");
        let mut counts = Vec::new();
        for size in [234, 2000] {
            let tx = conn.transaction().await.expect("transaction");
            crate::queue::lock_queue(&tx, 9101)
                .await
                .expect("reader lock");
            // An unrelated owned library slice: fallback candidates must be
            // found through the index, not by scanning this per entry.
            tx.execute(
                "INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at) \
                 VALUES (9901,9101,'Unrelated Library',300,9,'active',300,'not_started',NOW())",
                &[],
            )
            .await
            .expect("seed unrelated thread");
            tx.execute(
                "INSERT INTO issues (id,thread_id,issue_number,status,created_at,position) \
                 SELECT 200000+n,9901,(8000+n)::text,'unread',NOW(),n FROM generate_series(1,300) n",
                &[],
            )
            .await
            .expect("seed unrelated issues");
            tx.execute(
                "INSERT INTO cbl_sources (id,repository,revision_sha,synced_at,created_at,updated_at) \
                 VALUES (7109,'bounded-7109','rev-7109',NOW(),NOW(),NOW())",
                &[],
            )
            .await
            .expect("seed source");
            tx.execute(
                "INSERT INTO cbl_source_lists (id,source_id,source_path,name,declared_issue_count,content_hash,revision_sha,active,created_at,updated_at) \
                 VALUES (7109,7109,'bounded.cbl','Bounded',$1,'h-7109','rev-7109',TRUE,NOW(),NOW())",
                &[&size],
            )
            .await
            .expect("seed list");
            tx.execute(
                "INSERT INTO external_identities (id,provider,entity_type,external_id,metadata_json,created_at,updated_at) \
                 SELECT 30000+n,'comicvine','issue',format('7109-%s',n),'{}'::json,NOW(),NOW() FROM generate_series(1,$1::int) n",
                &[&size],
            )
            .await
            .expect("seed issue identities");
            tx.execute(
                "INSERT INTO cbl_source_entries (id,list_id,\"position\",series_name,issue_number,volume_year,publication_year,external_issue_identity_id,created_at) \
                 SELECT 40000+n,7109,n-1,format('Series %s',n%17),n::text,2020,2020,30000+n,NOW() FROM generate_series(1,$1::int) n",
                &[&size],
            )
            .await
            .expect("seed entries");
            let meta = CblListMeta {
                id: 7109,
                source_repository: "bounded-7109".to_string(),
                source_path: "bounded.cbl".to_string(),
                content_hash: "h-7109".to_string(),
                revision_sha: "rev-7109".to_string(),
                name: "Bounded".to_string(),
                declared_issue_count: Some(size),
            };
            let counted = CountingExec::new(&tx);
            let started = std::time::Instant::now();
            let entries = reconcile_entries_for_adoption(&counted, 9101, &meta)
                .await
                .expect("reconcile bounded source");
            let elapsed = started.elapsed();
            assert_eq!(entries.len(), size as usize, "every entry reconciled");
            assert!(
                counted.count() <= ADOPTION_RECONCILE_MAX_STATEMENTS,
                "{size} entries took {} statements (budget {ADOPTION_RECONCILE_MAX_STATEMENTS})",
                counted.count()
            );
            counts.push(counted.count());
            eprintln!(
                "7109 reconcile: size={size} statements={} elapsed={elapsed:?}",
                counted.count()
            );
            tx.rollback().await.expect("rollback");
        }
        assert_eq!(
            counts[0], counts[1],
            "reconcile statement count grew with entry count: {counts:?}"
        );
    }

    #[tokio::test]
    async fn rehearsal_unknown_identity_fails_closed_and_queries_stay_bounded() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("rehearsal connection");
        let tx = conn
            .build_transaction()
            .read_only(true)
            .start()
            .await
            .expect("rehearsal transaction");

        // Safe unknown identity: an issue with no row, no mapping and no
        // catalog link yields a review reason and no invented volume evidence.
        let unknown = vec![fact(Some(9999), None)];
        let unknown_state = load_collection_guard_state(&tx, 9101, &unknown)
            .await
            .expect("unknown guard state");
        assert!(unknown_state.issue_volumes.is_empty());
        assert_eq!(
            guard_check(&unknown_state, &unknown[0]).map(|(reason, _)| reason),
            Some("collection_identity_requires_review".to_string())
        );

        // Cross-owner shared reference: reader B uses the same catalog issue
        // as reader A, but A's volume exclusion must never apply to B.
        let other = vec![fact(Some(9501), Some(9401))];
        let other_state = load_collection_guard_state(&tx, 9102, &other)
            .await
            .expect("other reader guard state");
        assert_eq!(
            guard_check(&other_state, &other[0]).map(|(reason, _)| reason),
            None,
            "foreign exclusion leaked across readers"
        );

        // Bounded queries: ten facts must cost the same statements as one.
        let single = CountingExec::new(&tx);
        let one = vec![fact(Some(9301), None)];
        let _ = load_collection_guard_state(&single, 9101, &one)
            .await
            .expect("single fact guard state");
        let repeated = (0..10).map(|_| fact(Some(9301), None)).collect::<Vec<_>>();
        let many = CountingExec::new(&tx);
        let _ = load_collection_guard_state(&many, 9101, &repeated)
            .await
            .expect("repeated facts guard state");
        assert!(single.count() > 0, "the loader must execute real SQL");
        assert!(
            single.count() <= 8,
            "guard loader used {} statements for one fact",
            single.count()
        );
        assert_eq!(
            many.count(),
            single.count(),
            "guard loader grew with the number of facts"
        );

        tx.rollback().await.expect("rollback rehearsal transaction");
    }

    #[tokio::test]
    async fn rehearsal_rollback_restores_exclusion_state() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("rollback connection");
        let tx = conn
            .build_transaction()
            .start()
            .await
            .expect("rollback transaction");
        let fact = vec![fact(Some(9501), Some(9401))];

        let before = load_collection_guard_state(&tx, 9102, &fact)
            .await
            .expect("before rollback state");
        assert!(
            guard_check(&before, &fact[0]).is_none(),
            "reader B starts unexcluded"
        );

        tx.execute(
            "INSERT INTO collection_exclusions \
             (id, user_id, provider, external_volume_id, created_at) \
             VALUES (9801, 9102, 'comicvine', '4050-1000', NOW())",
            &[],
        )
        .await
        .expect("insert rehearsal exclusion");
        let during = load_collection_guard_state(&tx, 9102, &fact)
            .await
            .expect("during rollback state");
        assert_eq!(
            guard_check(&during, &fact[0]).map(|(reason, _)| reason),
            Some("collection_volume_excluded".to_string())
        );

        tx.rollback().await.expect("rollback exclusion");

        let check = conn
            .build_transaction()
            .read_only(true)
            .start()
            .await
            .expect("post-rollback transaction");
        let after = load_collection_guard_state(&check, 9102, &fact)
            .await
            .expect("after rollback state");
        assert!(
            guard_check(&after, &fact[0]).is_none(),
            "rollback must restore the original guard state"
        );
        check
            .rollback()
            .await
            .expect("rollback post-rollback transaction");
    }

    /// #7109: materializing into a reader-excluded thread must not resurrect
    /// it as `active` in the Queue. The batch tracking update re-derives
    /// counters for every affected thread; a thread the reader excluded
    /// (`status = 'excluded'`) keeps that status and its zero queue position
    /// while its counters still refresh, exactly like the per-issue writer.
    #[tokio::test]
    async fn adoption_materialization_preserves_excluded_thread_status_7109() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("connection");
        let tx = conn.transaction().await.expect("transaction");
        crate::queue::lock_queue(&tx, 9102)
            .await
            .expect("reader lock");
        tx.execute(
            "INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at) \
             VALUES (9951,9102,'Excluded Run',1,0,'excluded',1,'not_started',NOW())",
            &[],
        )
        .await
        .expect("seed excluded thread");
        tx.execute(
            "INSERT INTO issues (id,thread_id,issue_number,status,created_at,position) \
             VALUES (9952,9951,'1','unread',NOW(),1)",
            &[],
        )
        .await
        .expect("seed excluded issue");
        tx.execute(
            "INSERT INTO external_identities (id,provider,entity_type,external_id,metadata_json,created_at,updated_at) \
             VALUES (10001,'comicvine','issue','7109-excluded-2','{}'::json,NOW(),NOW())",
            &[],
        )
        .await
        .expect("seed issue identity");
        // Resolve into the excluded thread by its confirmed series identity:
        // the missing entry targets the thread through the series mapping.
        tx.execute(
            "INSERT INTO external_identities (id,provider,entity_type,external_id,metadata_json,created_at,updated_at) \
             VALUES (10002,'comicvine','series','4050-7109-excluded','{}'::json,NOW(),NOW())",
            &[],
        )
        .await
        .expect("seed series identity");
        tx.execute(
            "INSERT INTO thread_external_series_mappings (thread_id,external_identity_id,status,evidence_source,created_at,updated_at) \
             VALUES (9951,10002,'confirmed','test',NOW(),NOW())",
            &[],
        )
        .await
        .expect("seed series mapping");
        let planned = vec![json!({
            "cbl_position": 1,
            "series_name": "Excluded Run",
            "adoption_decision": "would_create_missing",
            "issue_number": "2",
            "comicvine_issue_id": "7109-excluded-2",
            "external_issue_identity_id": 10001,
            "external_series_identity_id": 10002
        })
        .as_object()
        .expect("entry")
        .clone()];
        let result = materialize_adoption_entries_tx(
            &tx,
            &AdoptionMaterializeCtx {
                user_id: 9102,
                planned: &planned,
                series_overrides: &Default::default(),
                previous_source_issue_ids: &[],
            },
        )
        .await
        .unwrap_or_else(|_| panic!("materialize into excluded thread failed"));
        assert_eq!(result.created_positions, vec![1]);
        let row = tx
            .query_one(
                "SELECT status, queue_position, total_issues, issues_remaining \
                 FROM threads WHERE id = 9951",
                &[],
            )
            .await
            .expect("excluded thread row");
        let status: String = row.get(0);
        let queue_position: i32 = row.get(1);
        let total: i32 = row.get(2);
        let remaining: i32 = row.get(3);
        assert_eq!(status, "excluded", "excluded thread must stay excluded");
        assert_eq!(queue_position, 0, "excluded thread must keep no Queue slot");
        assert_eq!((total, remaining), (2, 2), "counters still refresh");
        tx.rollback().await.expect("rollback");
    }

    /// #7109: reconciliation with a collection-volume exclusion present must
    /// stay inside the measured budget at 234 and 2000 entries. The guard
    /// loader expands identity/thread/issue evidence only when exclusions
    /// exist, so this asserts the worst-case reconcile shape, not the
    /// entitled-reader shortcut.
    #[tokio::test]
    async fn adoption_reconcile_with_exclusion_stays_bounded_7109() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("connection");
        let mut counts = Vec::new();
        for size in [234, 2000] {
            let tx = conn.transaction().await.expect("transaction");
            crate::queue::lock_queue(&tx, 9101)
                .await
                .expect("reader lock");
            tx.execute(
                "INSERT INTO cbl_sources (id,repository,revision_sha,synced_at,created_at,updated_at) \
                 VALUES (7110,'bounded-7109-excluded','rev-7110',NOW(),NOW(),NOW())",
                &[],
            )
            .await
            .expect("seed source");
            tx.execute(
                "INSERT INTO cbl_source_lists (id,source_id,source_path,name,declared_issue_count,content_hash,revision_sha,active,created_at,updated_at) \
                 VALUES (7110,7110,'bounded-excluded.cbl','Bounded Excluded',$1,'h-7110','rev-7110',TRUE,NOW(),NOW())",
                &[&size],
            )
            .await
            .expect("seed list");
            tx.execute(
                "INSERT INTO external_identities (id,provider,entity_type,external_id,metadata_json,created_at,updated_at) \
                 SELECT 31000+n,'comicvine','issue',format('7110-%s',n),'{}'::json,NOW(),NOW() FROM generate_series(1,$1::int) n",
                &[&size],
            )
            .await
            .expect("seed issue identities");
            tx.execute(
                "INSERT INTO cbl_source_entries (id,list_id,\"position\",series_name,issue_number,volume_year,publication_year,external_issue_identity_id,created_at) \
                 SELECT 41000+n,7110,n-1,format('Series %s',n%17),n::text,2020,2020,31000+n,NOW() FROM generate_series(1,$1::int) n",
                &[&size],
            )
            .await
            .expect("seed entries");
            let meta = CblListMeta {
                id: 7110,
                source_repository: "bounded-7109-excluded".to_string(),
                source_path: "bounded-excluded.cbl".to_string(),
                content_hash: "h-7110".to_string(),
                revision_sha: "rev-7110".to_string(),
                name: "Bounded Excluded".to_string(),
                declared_issue_count: Some(size),
            };
            let counted = CountingExec::new(&tx);
            let entries = reconcile_entries_for_adoption(&counted, 9101, &meta)
                .await
                .expect("reconcile with exclusion present");
            assert_eq!(entries.len(), size as usize, "every entry reconciled");
            assert!(
                counted.count() <= ADOPTION_RECONCILE_MAX_STATEMENTS,
                "{size} entries with exclusion took {} statements (budget {ADOPTION_RECONCILE_MAX_STATEMENTS})",
                counted.count()
            );
            counts.push(counted.count());
            eprintln!(
                "7109 reconcile-excluded: size={size} statements={}",
                counted.count()
            );
            tx.rollback().await.expect("rollback");
        }
        assert_eq!(
            counts[0], counts[1],
            "excluded reconcile statement count grew with entry count: {counts:?}"
        );
    }
}
