//! Canonical Rust-backed `/api/v2/creators*` analytics (#4836).
//!
//! This module is the v2 replacement for the browser-called creator family in
//! `app/api/creators.py`. Every operation is scoped to the authenticated user's
//! own library and served from one bounded, set-based read of that library;
//! there is no per-row fan-out and no Python enrichment hop.
//!
//! Wire shapes mirror the Python Pydantic responses exactly: field names,
//! nullability, ordering, rounding and the literal explanation strings are
//! preserved so the existing React consumers need only switch their base path
//! from `/api/v1` to `/api/v2`.
//!
//! Python handlers remain mounted until authenticated production traffic proves
//! the native v2 ingress; deployed Vercel rewrites shadow them after cutover.

#![forbid(unsafe_code)]

mod affinity_feature_group;
pub mod affinity_handler;
mod affinity_identity;
pub mod affinity_loading;
mod aggregates;
mod creator_credits;
mod creators_v2_identity;
mod detail;
mod detail_load;
#[cfg(test)]
mod detail_reference;
mod detail_sql;
mod discovery;
mod discovery_loader;
mod discovery_ranking;
mod drilldown;
mod drilldown_coverage;
mod drilldown_ratings;
mod handlers;
mod keys_math;
mod library;
mod library_load;
mod list_compare;
mod list_page;
mod page_cursor;
mod semantic_credits;
pub mod showcase;
mod summaries;
mod tag_features;
mod team_chemistry;
mod types;
mod types_views;

use aggregates::*;
use detail::*;
use detail_load::*;
#[cfg(test)]
use detail_reference::*;
use drilldown::*;
use drilldown_coverage::*;
use drilldown_ratings::*;
pub use handlers::*;
use keys_math::*;
use library::*;
use library_load::*;
use list_compare::*;
use team_chemistry::*;
pub use types::*;
pub use types_views::*;

/// The creators operations, registered from their handlers (#6763).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(handlers::list_creators))
        .routes(utoipa_axum::routes!(handlers::get_summaries))
        .routes(utoipa_axum::routes!(handlers::get_comparison))
        .routes(utoipa_axum::routes!(handlers::get_discoveries))
        .routes(utoipa_axum::routes!(handlers::get_team_chemistry))
        .routes(utoipa_axum::routes!(handlers::get_detail))
        .routes(utoipa_axum::routes!(handlers::get_series_issues))
        .routes(utoipa_axum::routes!(handlers::get_metric_drilldown))
        .routes(utoipa_axum::routes!(
            handlers::get_rating_distribution_drilldown
        ))
        .routes(utoipa_axum::routes!(handlers::get_role_drilldown))
        .routes(utoipa_axum::routes!(handlers::get_series_drilldown))
        .routes(utoipa_axum::routes!(affinity_handler::get_issue_affinity))
}

use creator_credits::CV_PERSON_CREDITS;

use crate::{
    auth::VerifiedAccessClaims,
    db::{checkout, query_error},
    ApiError, AppState,
};
use axum::{
    extract::{rejection::QueryRejection, Path, Query, State},
    http::StatusCode,
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use utoipa::{IntoParams, ToSchema};

const HEADLINE_ROLES: &[&str] = &[
    "writer", "artist", "penciler", "inker", "colorist", "letterer",
];
const TEAM_ELIGIBLE_ROLES: &[&str] = &["writer", "artist", "penciler", "inker", "colorist"];
const MANUAL_CREATOR_ID_BASE: i64 = 1_000_000_000;
const MAX_COMPARISON_CREATORS: usize = 4;
const MIN_COMPARISON_CREATORS: usize = 2;
const MAX_CREATOR_KEYS: usize = 50;
const MAX_SERIES_AGGREGATES: usize = 5;
const MAX_ISSUE_REFS: usize = 5;
const MAX_RANKED_TEAM_PAIRS: usize = 10;
const MAX_SHARED_SERIES: usize = 5;
const MAX_DISCOVERY_ENTRIES: usize = 10;
const MIN_RATED_FOR_RELIABLE: usize = 5;
const MIN_SERIES_SAMPLE: usize = 3;
const INDIVIDUAL_ISSUE_LIMIT: usize = 6;
const MIN_SHARED_TEAM_SAMPLE: usize = 3;
const TREND_MIN_SAMPLE: usize = 6;
const TREND_MIN_DELTA: f64 = 0.5;
const RATING_BUCKETS: [f64; 10] = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0];

const INSUFFICIENT_SERIES_MESSAGE: &str = "Not enough rated issues in a single series yet. A series needs at least 3 rated issues before it is compared as strongest or weakest.";
const INCOMPLETE_METADATA_SERIES_MESSAGE: &str =
    "Series with enough rated issues are not compared yet because creator metadata is still incomplete.";
const NON_HEADLINE_SERIES_MESSAGE: &str = "Series with enough rated issues are not compared yet because some of those ratings come from credits that do not count toward your average.";

fn bad_request(msg: impl Into<String>) -> ApiError {
    ApiError::with_status(StatusCode::BAD_REQUEST, msg.into())
}

fn not_found(msg: impl Into<String>) -> ApiError {
    ApiError::NotFound(msg.into())
}

#[cfg(test)]
mod drilldown_tests;
#[cfg(test)]
mod tests;
