//! Explainable candidate discovery for the mapping surface (#6348).
//!
//! `GET /api/v2/comicvine/search/series/explainable` ranks provider volumes
//! against the local series context and returns every candidate with
//! human-readable evidence. The local context is assembled from:
//!
//! - confirmed sibling issues in the same thread (their hydrated ComicVine
//!   issue identities carry `volume.id` in `external_identities.metadata_json`);
//! - the thread's confirmed series mapping (publisher/start year/aliases from
//!   the series identity document, plus its volume id as a hint);
//! - CBL source entries whose series name matches the local series or one of
//!   its aliases (their series identities contribute volume-id hints and
//!   cross-source spelling aliases).
//!
//! A pasted ComicVine volume or issue URL short-circuits text search: the URL
//! is resolved to its volume and returned with URL evidence so the reader can
//! map even when the local title resembles nothing on the provider.
//!
//! The handler never writes. Mapping happens through the existing confirm
//! endpoints; this endpoint only explains what it found.

use std::collections::HashSet;

use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    coerce_provider_i64, coerce_provider_int, encode_query, not_found, parse_comicvine_url,
    provider_image_url, provider_key, provider_string, provider_volume, python_int, python_str,
    publisher_name, resolved_issue, resolved_volume, search_result, unprocessable,
    validation_failed, ParsedResource,
};
use crate::{
    auth::AuthenticatedUser, comicvine_matching::MatchIssue, db, ApiError, AppState,
};

/// Evidence item explaining why a candidate volume matches.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct ComicVineMatchEvidence {
    /// Type of evidence: "url", "sibling_volume", "alias", "cbl_source",
    /// "publisher_year", "fuzzy_title", "exact_title" or "conflict".
    pub evidence_type: String,
    /// Human-readable description of the evidence.
    pub description: String,
}

/// A candidate volume with explainable matching evidence.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct ComicVineVolumeCandidate {
    pub comicvine_volume_id: i32,
    pub name: String,
    pub publisher: Option<String>,
    pub start_year: Option<i32>,
    pub issue_count: Option<i32>,
    pub site_detail_url: Option<String>,
    pub image_url: Option<String>,
    /// Match score. Matching starts from a ~0..1 evidence-weighted sum and is
    /// clamped at zero; URL-resolved candidates are pinned at 1.0. Higher is
    /// stronger; the reader may always pick a lower-ranked candidate.
    pub score: f64,
    /// Evidence explaining why this candidate matches.
    pub evidence: Vec<ComicVineMatchEvidence>,
}

/// Partial-result accounting for one explainable search.
///
/// The search endpoint never writes, so `saved` and `unchanged` are always
/// zero; they exist so every renderer of this contract can speak the same
/// four-count vocabulary as the series-mapping commit summary. `unresolved`
/// is 1 when the response carries no usable candidate for the origin context,
/// else 0. `conflict` counts returned candidates whose evidence includes a
/// conflict (for example a publisher disagreement), which is what the reader
/// must review by hand. Populated on every path, including errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct ComicVineSearchSummary {
    pub saved: i64,
    pub unchanged: i64,
    pub unresolved: i64,
    pub conflict: i64,
}

impl ComicVineSearchSummary {
    fn for_candidates(candidates: &[ComicVineVolumeCandidate]) -> Self {
        let conflict = candidates
            .iter()
            .filter(|candidate| {
                candidate
                    .evidence
                    .iter()
                    .any(|evidence| evidence.evidence_type == "conflict")
            })
            .count() as i64;
        Self {
            saved: 0,
            unchanged: 0,
            unresolved: i64::from(candidates.is_empty()),
            conflict,
        }
    }
}

/// Enhanced search response with explainable candidates.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ComicVineExplainableSearchResponse {
    pub query: String,
    pub candidates: Vec<ComicVineVolumeCandidate>,
    pub total_available: Option<i64>,
    pub offset: i32,
    pub limit: i32,
    pub has_more: bool,
    pub next_offset: Option<i64>,
    /// If true, the search used local thread context for explainable matching.
    pub used_thread_context: bool,
    /// Why no usable candidate was returned; `null` when candidates were
    /// produced. Distinguishes "no match", "provider not configured" and
    /// "unusable provider response" instead of conflating them.
    pub reason: Option<String>,
    /// Concrete next steps when `reason` is set; empty otherwise.
    pub next_steps: Vec<String>,
    /// Four-count partial-result accounting; see [`ComicVineSearchSummary`].
    pub summary: ComicVineSearchSummary,
}

impl ComicVineExplainableSearchResponse {
    fn empty(
        query: String,
        offset: i32,
        limit: i32,
        used_thread_context: bool,
        reason: Option<String>,
        next_steps: Vec<String>,
    ) -> Self {
        Self {
            query,
            candidates: Vec::new(),
            total_available: Some(0),
            offset,
            limit,
            has_more: false,
            next_offset: None,
            used_thread_context,
            reason,
            next_steps,
            summary: ComicVineSearchSummary::for_candidates(&[]),
        }
    }
}

/// Enhanced search query with optional thread context for explainable matching.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ExplainableSearchQuery {
    pub q: String,
    #[serde(default = "super::default_limit", deserialize_with = "super::de_lax_i32")]
    pub limit: i32,
    #[serde(default, deserialize_with = "super::de_lax_i32")]
    pub offset: i32,
    #[serde(default, deserialize_with = "super::de_lax_opt_i32")]
    pub thread_id: Option<i32>,
    #[serde(default, deserialize_with = "super::de_lax_opt_i32")]
    pub origin_issue_id: Option<i32>,
}

const NO_MATCH_NEXT_STEPS: [&str; 3] = [
    "Try a shorter or different series title",
    "Paste a ComicVine volume or issue URL",
    "Map the issue manually from the series page",
];

fn no_match_next_steps() -> Vec<String> {
    NO_MATCH_NEXT_STEPS.iter().map(|step| (*step).to_string()).collect()
}

/// Local context the matcher uses to rank candidates. Assembled per request
/// from rows the caller owns; never cached across requests.
struct ThreadContext {
    thread_title: String,
    issues: Vec<(i32, String)>,
    origin_issue_number: Option<String>,
    origin_issue_id: Option<i32>,
    publisher: Option<String>,
    start_year: Option<i32>,
    aliases: Vec<String>,
    volume_hint_ids: Vec<i32>,
    source_volume_ids: Vec<i32>,
}
