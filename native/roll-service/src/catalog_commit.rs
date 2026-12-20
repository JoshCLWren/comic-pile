//! Authenticated series-mapping commit (same-path Rust cutover for #4846).
//! Preserves the Python wire contract: POST /api/v2/series-mapping-commits.
//! Preview token verification and plan/state-digest revalidation must remain
//! compatible with the Python preview implementation until #4842 migrates preview.

pub(crate) mod approval_validation;
mod approved_row_guard;
mod confirmed_links;
mod cover_persist;
mod issue_label;
mod metadata_merge;
mod mismatch_evidence;
mod reading_graph_guard;
mod sibling_rows;
mod volume_identity;
mod commit_handler;
mod persist;
mod plan_build;
mod plan_support;
mod preview_token;
mod queue_bootstrap;
mod row_classify;

pub use commit_handler::*;
use persist::*;
use plan_build::*;
pub(crate) use plan_support::*;
pub(crate) use preview_token::*;
use queue_bootstrap::*;
use row_classify::*;

use crate::comicvine_matching::NormalizedIssueLabel;
use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Json as AxumJson, State},
    Json,
};
use cover_persist::{
    hydrate_approved_covers, hydration_queued_issue_ids, record_cover_outcome, CoverOutcome,
};
use hmac::{digest::KeyInit, Hmac, Mac};
use issue_label::{
    equivalent_label_counts, issue_label_unidentifiable, issue_labels_match,
    matching_label_indices, normalized_issue_label,
};
use metadata_merge::fill_missing_metadata;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use mismatch_evidence::{bootstrap_basis, with_explicit_selection};
use reading_graph_guard::{before_overlap_volume_change, SharedIssueReaders};
use volume_identity::volume_identity_matches;

type HmacSha256 = Hmac<Sha256>;

const COMMIT_ENDPOINT: &str = "catalog_series_mapping_commit";
const BULK_SAFE_CLASSIFICATION: &str = "safe_exact_match";
const LEFTOVER_CLASSIFICATIONS: &[&str] = &[
    "needs_review_ambiguous",
    "needs_review_conflict",
    "unresolved",
    "excluded_special",
];
const ERROR_PREVIEW_STALE: &str = "preview_stale";
const ERROR_PREVIEW_EXPIRED: &str = "preview_expired";
const ERROR_CONFIRMED_MAPPING_CONFLICT: &str = "confirmed_mapping_conflict";
const ERROR_IDEMPOTENCY_CONFLICT: &str = "idempotency_conflict";
const ERROR_INVALID_APPROVED_ROW: &str = "invalid_approved_row";
const ERROR_NO_APPLICABLE_ROWS: &str = "no_applicable_rows";
const USER_SERIES_CONFIRMATION_EVIDENCE_SOURCE: &str = "user_series_confirmation";
const SCOPE_MODE_CONFIRMED_ORIGIN: &str = "confirmed_origin";

#[derive(Deserialize, utoipa::ToSchema)]
pub struct CommitRequest {
    pub preview_token: String,
    pub idempotency_key: String,
    #[serde(default)]
    pub approved_row_ids: Vec<String>,
}

#[derive(Serialize, Deserialize, utoipa::ToSchema)]
pub struct CommitSeriesMapping {
    pub provider: String,
    pub external_id: String,
    pub status: String,
    pub evidence_source: String,
}

/// A selected row that could not be applied, with a safe row-level reason.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, utoipa::ToSchema)]
pub struct RefusedRow {
    pub row_id: String,
    pub issue_id: Option<i32>,
    pub thread_id: Option<i32>,
    pub reason_code: String,
    pub correlation_id: String,
}

#[derive(Serialize, Deserialize, utoipa::ToSchema)]
pub struct CommitResponse {
    pub idempotency_key: String,
    pub confirmed_issue_ids: Vec<i32>,
    pub already_confirmed_issue_ids: Vec<i32>,
    pub needs_review_issue_ids: Vec<i32>,
    pub hydration_queued_issue_ids: Vec<i32>,
    pub series_mapping: CommitSeriesMapping,
    /// Refused approved rows are reported instead of silently remapped. Old
    /// receipts predate this field and deserialize it as an empty list.
    #[serde(default)]
    pub refused_rows: Vec<RefusedRow>,
    /// Per-applied-row cover result. A confirmed identity whose provider has no
    /// artwork is `unresolved` with its own reason, not a failed commit. Old
    /// receipts predate this field and deserialize it as an empty list.
    #[serde(default)]
    pub cover_outcomes: Vec<CoverOutcome>,
}

/// Mounts `POST /api/v2/series-mapping-commits` from its annotated handler, so
/// the served route and the published contract are one declaration (#6760).
pub(crate) fn contract_routes(
) -> utoipa_axum::router::OpenApiRouter<std::sync::Arc<crate::AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(
            commit_handler::commit_series_mapping_handler
        ))
}

#[cfg(test)]
#[path = "catalog_commit/graph_guard_tests.rs"]
mod graph_guard_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod persist_tests;

#[cfg(test)]
mod bootstrap_tests;
