//! Per-family route registration.
//!
//! Each family file owns its inner-router routes (`mount`) and its Vercel
//! ingress allowlist routes (`ingress`), so adding or changing a route edits
//! only that family file and never a shared registry. Only a brand-new family
//! adds a `mod` line here and one call in each of `mount_all` / `ingress_all`.

use crate::*;

mod activity;
mod auth;
mod bug_reports;
mod catalog_commit;
mod catalog_series_mapping_preview;
mod cbl_candidates_v2;
mod cbl_catalog;
mod cbl_sources_v2;
mod comicvine_issue;
mod comicvine_v2;
mod continuity_plans;
mod continuity_plans_project_preview;
mod creators_v2;
mod custom_cbl;
mod demo;
mod dependencies;
mod dependency_groups;
mod dice_api;
mod factory_github_oauth;
mod factory_github_runs;
mod global_cbl;
mod health;
mod issue_duplicate_reconciliation;
mod issue_handler;
mod issue_identity;

mod issue_mutation;
mod issue_read;
mod issue_read_state;
mod legacy_dependencies;
mod library_search;
mod metrics;
mod preferences;
mod queue;
mod queue_exclusions;
mod reader_context;
mod reader_stats;
mod reading_boundary;
mod reading_graph;
mod reading_list;
mod reading_list_replacement;
mod reading_mode;
mod reading_orders;
mod reading_plan_reader;
mod reading_plan_recovery;
mod reading_plan_sync;
mod releases;
mod retired_aliases;
mod roll_offer;
mod roll_reset;
mod roll_resources;
mod roll_switch_prerequisite;
mod roll_tag_filters;
mod session_details;
mod session_history;
mod session_list;
mod story_arc_groups;
mod tags;
mod thread_issues;
mod thread_lifecycle;
mod thread_ordering;
mod threads;
mod undo_apply;
mod undo_snapshots;

// One `let` per family keeps each registration a single-line, merge-friendly edit.
#[allow(clippy::let_and_return)]
pub(crate) fn mount_all(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    let router = activity::mount(router);
    let router = auth::mount(router);
    let router = bug_reports::mount(router);
    let router = catalog_commit::mount(router);
    let router = catalog_series_mapping_preview::mount(router);
    let router = cbl_catalog::mount(router);
    let router = cbl_sources_v2::mount(router);
    let router = cbl_candidates_v2::mount(router);
    let router = comicvine_issue::mount(router);
    let router = comicvine_v2::mount(router);
    let router = continuity_plans::mount(router);
    let router = continuity_plans_project_preview::mount(router);
    let router = creators_v2::mount(router);
    let router = custom_cbl::mount(router);
    let router = demo::mount(router);
    let router = dependencies::mount(router);
    let router = dependency_groups::mount(router);
    let router = dice_api::mount(router);
    let router = factory_github_oauth::mount(router);
    let router = factory_github_runs::mount(router);
    let router = global_cbl::mount(router);
    let router = health::mount(router);
    let router = issue_duplicate_reconciliation::mount(router);
    let router = issue_handler::mount(router);
    let router = issue_identity::mount(router);
    let router = issue_mutation::mount(router);
    let router = issue_read::mount(router);
    let router = issue_read_state::mount(router);
    let router = legacy_dependencies::mount(router);
    let router = library_search::mount(router);
    let router = metrics::mount(router);
    let router = preferences::mount(router);
    let router = queue::mount(router);
    let router = queue_exclusions::mount(router);
    let router = reader_context::mount(router);
    let router = reader_stats::mount(router);
    let router = reading_boundary::mount(router);
    let router = reading_graph::mount(router);
    let router = reading_list::mount(router);
    let router = reading_list_replacement::mount(router);
    let router = reading_mode::mount(router);
    let router = reading_orders::mount(router);
    let router = reading_plan_reader::mount(router);
    let router = reading_plan_recovery::mount(router);
    let router = reading_plan_sync::mount(router);
    let router = releases::mount(router);
    let router = retired_aliases::mount(router);
    let router = roll_offer::mount(router);
    let router = roll_reset::mount(router);
    let router = roll_resources::mount(router);
    let router = roll_switch_prerequisite::mount(router);
    let router = roll_tag_filters::mount(router);
    let router = session_details::mount(router);
    let router = session_history::mount(router);
    let router = session_list::mount(router);
    let router = story_arc_groups::mount(router);
    let router = tags::mount(router);
    let router = thread_issues::mount(router);
    let router = thread_lifecycle::mount(router);
    let router = thread_ordering::mount(router);
    let router = threads::mount(router);
    let router = undo_apply::mount(router);
    let router = undo_snapshots::mount(router);
    router
}

/// Register every ingress allowlist route, dispatching each to `native_dispatch`.
#[allow(clippy::let_and_return)]
pub fn ingress_all<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    let router = activity::ingress(router, native_dispatch.clone());
    let router = auth::ingress(router, native_dispatch.clone());
    let router = bug_reports::ingress(router, native_dispatch.clone());
    let router = catalog_commit::ingress(router, native_dispatch.clone());
    let router = catalog_series_mapping_preview::ingress(router, native_dispatch.clone());
    let router = cbl_catalog::ingress(router, native_dispatch.clone());
    let router = cbl_sources_v2::ingress(router, native_dispatch.clone());
    let router = cbl_candidates_v2::ingress(router, native_dispatch.clone());
    let router = comicvine_issue::ingress(router, native_dispatch.clone());
    let router = comicvine_v2::ingress(router, native_dispatch.clone());
    let router = continuity_plans::ingress(router, native_dispatch.clone());
    let router = creators_v2::ingress(router, native_dispatch.clone());
    let router = custom_cbl::ingress(router, native_dispatch.clone());
    let router = dependencies::ingress(router, native_dispatch.clone());
    let router = dependency_groups::ingress(router, native_dispatch.clone());
    let router = dice_api::ingress(router, native_dispatch.clone());
    let router = factory_github_oauth::ingress(router, native_dispatch.clone());
    let router = factory_github_runs::ingress(router, native_dispatch.clone());
    let router = global_cbl::ingress(router, native_dispatch.clone());
    let router = issue_duplicate_reconciliation::ingress(router, native_dispatch.clone());
    let router = issue_handler::ingress(router, native_dispatch.clone());
    let router = issue_identity::ingress(router, native_dispatch.clone());
    let router = issue_mutation::ingress(router, native_dispatch.clone());
    let router = issue_read::ingress(router, native_dispatch.clone());
    let router = issue_read_state::ingress(router, native_dispatch.clone());
    let router = legacy_dependencies::ingress(router, native_dispatch.clone());
    let router = library_search::ingress(router, native_dispatch.clone());
    let router = metrics::ingress(router, native_dispatch.clone());
    let router = preferences::ingress(router, native_dispatch.clone());
    let router = queue::ingress(router, native_dispatch.clone());
    let router = queue_exclusions::ingress(router, native_dispatch.clone());
    let router = reader_context::ingress(router, native_dispatch.clone());
    let router = reader_stats::ingress(router, native_dispatch.clone());
    let router = reading_boundary::ingress(router, native_dispatch.clone());
    let router = reading_graph::ingress(router, native_dispatch.clone());
    let router = reading_list::ingress(router, native_dispatch.clone());
    let router = reading_list_replacement::ingress(router, native_dispatch.clone());
    let router = reading_mode::ingress(router, native_dispatch.clone());
    let router = reading_orders::ingress(router, native_dispatch.clone());
    let router = reading_plan_reader::ingress(router, native_dispatch.clone());
    let router = reading_plan_recovery::ingress(router, native_dispatch.clone());
    let router = reading_plan_sync::ingress(router, native_dispatch.clone());
    let router = releases::ingress(router, native_dispatch.clone());
    let router = roll_offer::ingress(router, native_dispatch.clone());
    let router = roll_reset::ingress(router, native_dispatch.clone());
    let router = roll_resources::ingress(router, native_dispatch.clone());
    let router = roll_switch_prerequisite::ingress(router, native_dispatch.clone());
    let router = roll_tag_filters::ingress(router, native_dispatch.clone());
    let router = session_details::ingress(router, native_dispatch.clone());
    let router = session_history::ingress(router, native_dispatch.clone());
    let router = session_list::ingress(router, native_dispatch.clone());
    let router = story_arc_groups::ingress(router, native_dispatch.clone());
    let router = tags::ingress(router, native_dispatch.clone());
    let router = thread_issues::ingress(router, native_dispatch.clone());
    let router = thread_lifecycle::ingress(router, native_dispatch.clone());
    let router = thread_ordering::ingress(router, native_dispatch.clone());
    let router = threads::ingress(router, native_dispatch.clone());
    let router = undo_apply::ingress(router, native_dispatch.clone());
    let router = undo_snapshots::ingress(router, native_dispatch.clone());
    router
}

/// Helper for tests: create an ingress test router that dispatches to `native_dispatch`.
///
/// This mirrors the Vercel entry point's ingress routes without requiring the
/// Vercel runtime. Tests can use this to verify route registration and HTTP responses.
#[cfg(test)]
pub fn ingress_test_router<D>(native_dispatch: D) -> Router
where
    D: axum::handler::Handler<impl Send + 'static, ()> + Clone + Send + Sync + 'static,
{
    let router = Router::new()
        .route("/api/v2/health", get(|| async {
            serde_json::json!({"status": "ok", "runtime": "rust", "service": "roll"})
        }))
        .route("/api/metrics", get(|| async {
            serde_json::json!({"uptime": 0, "request_count": 0})
        }))
        .route("/api/v2/demo-roll", get(|| async {
            serde_json::json!({
                "title": "Sample: The Dark Knight Returns (Demo)",
                "result": 4
            })
        }))
        .route(
            "/api/v2/continuityPlans/{*custom_method}",
            post(native_dispatch.clone()),
        )
        // Retired pins
        .route("/api/v2/readingSessions", post(|| async {
            (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/check-duplicates", post(|| async {
            (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/groups:batch", post(|| async {
            (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/reactivate", post(|| async {
            (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/{thread_id}", put(|| async {
            (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/{thread_id}", delete(|| async {
            (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route("/api/v1/threads/{thread_id}", get(|| async {
            (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        }))
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            post(|| async {
                (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
            }),
        )
        .route(
            "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
            get(|| async {
                (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
            }),
        )
        .fallback(|| async {
            (axum::http::StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"})))
        })
        .with_state(());

    ingress_all(router, native_dispatch)
}
