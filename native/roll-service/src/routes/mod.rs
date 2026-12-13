//! Per-family route registration.
//!
//! Each family file owns its routes (`mount`) in the single application
//! route registry, so adding or changing a route edits only that family
//! file. Only a brand-new family adds a `mod` line here and one call in
//! `mount_all`. The Vercel entry (`api/native_api.rs`) delegates `/api/*`
//! requests directly to the router built here (#6754); there is no second
//! ingress registry.

use crate::*;

mod activity;
mod auth;
mod bootstrap;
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
mod dismiss_pending;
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
    let router = bootstrap::mount(router);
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
    let router = dismiss_pending::mount(router);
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
