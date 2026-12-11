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

use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    coerce_provider_i64, coerce_provider_int, encode_query, parse_comicvine_url,
    provider_image_url, provider_key, provider_string, provider_volume, python_int, python_str,
    publisher_name, resolved_issue, resolved_volume, search_result, validation_failed,
    ParsedResource,
};
use super::explain_context::{load_thread_context, string_list};
use super::explain_url::url_candidate_response;
use crate::{auth::AuthenticatedUser, comicvine_matching::MatchIssue, ApiError, AppState};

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
    pub(super) fn for_candidates(candidates: &[ComicVineVolumeCandidate]) -> Self {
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
    pub(super) fn empty(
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

/// Scores are produced on a ~0..1 evidence-weighted scale; pass them through
/// clamped at zero. They are intentionally not rescaled to 0..=100: the
/// wire contract documents raw match weight and the UI renders it directly.
fn candidate_score(raw: f64) -> f64 {
    if raw.is_finite() {
        raw.max(0.0)
    } else {
        0.0
    }
}

/// Categorize evidence type from its description.
///
/// This is a best-effort heuristic for the wire format. The matching module
/// already knows the exact evidence type; this function exists only to keep
/// the current response shape stable while the frontend consumes structured
/// evidence types directly.
fn categorize_evidence(description: &str) -> String {
    let lower = description.to_lowercase();
    if lower.contains("sibling") {
        "sibling_volume".to_string()
    } else if lower.contains("cbl") || lower.contains("source volume") {
        "cbl_source".to_string()
    } else if lower.contains("alias") {
        "alias".to_string()
    } else if lower.contains("publisher differs") || lower.contains("conflict") {
        "conflict".to_string()
    } else if lower.contains("publisher matches") || lower.contains("start year") {
        "publisher_year".to_string()
    } else if lower.contains("exact title") {
        "exact_title".to_string()
    } else if lower.contains("fuzzy title") {
        "fuzzy_title".to_string()
    } else {
        "other".to_string()
    }
}

/// `GET /api/v2/comicvine/search/series/explainable`.
/// Enhanced search that returns ranked candidates with explainable evidence
/// when thread context is provided.
pub async fn explainable_search_series(
    State(state): State<std::sync::Arc<AppState>>,
    user: AuthenticatedUser,
    query: Result<Query<ExplainableSearchQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<ComicVineExplainableSearchResponse>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    // Python `Query(min_length=1, max_length=200)`, `limit` ge=1 le=50, `offset` ge=0.
    if query.q.is_empty() || query.q.chars().count() > 200 {
        return Err(unprocessable("q length out of range"));
    }
    if !(1..=50).contains(&query.limit) {
        return Err(unprocessable("limit out of range"));
    }
    if query.offset < 0 {
        return Err(unprocessable("offset out of range"));
    }
    let (limit, offset) = (query.limit, query.offset);

    let context =
        load_thread_context(&state, &user, query.thread_id, query.origin_issue_id).await?;
    let used_thread_context = context.is_some();

    // A pasted volume or issue URL resolves directly to its volume instead of
    // being searched as text.
    if let Some(parsed) = parse_comicvine_url(query.q.trim()) {
        return url_candidate_response(&state, query, parsed, used_thread_context).await;
    }

    let Some(key) = provider_key() else {
        return Ok(Json(ComicVineExplainableSearchResponse::empty(
            query.q,
            offset,
            limit,
            used_thread_context,
            Some(
                "ComicVine is not configured on this server, so the series cannot be searched."
                    .to_string(),
            ),
            vec![
                "Ask the site operator to configure ComicVine".to_string(),
                "Map the issue manually from the series page once search is available".to_string(),
            ],
        )));
    };
    let page = i64::from(offset) / i64::from(limit) + 1;
    let extra = format!(
        "&query={}&resources=volume&limit={limit}&page={page}\
         &field_list=id,name,publisher,start_year,count_of_issues,site_detail_url,image,aliases",
        encode_query(&query.q)
    );
    let payload = state
        .comicvine_limits
        .call(&state.outbound, "search", &extra, &key)
        .await
        .map_err(|failure| {
            tracing::warn!(?failure, "comicvine series search failed");
            ApiError::Internal("Internal server error".to_owned())
        })?;
    let Some(rows) = payload.get("results").and_then(Value::as_array) else {
        return Ok(Json(ComicVineExplainableSearchResponse::empty(
            query.q,
            offset,
            limit,
            used_thread_context,
            Some("ComicVine returned an unexpected response.".to_string()),
            vec![
                "Try again in a moment".to_string(),
                "Paste a ComicVine volume or issue URL instead".to_string(),
            ],
        )));
    };

    // Build provider issues plus the volume-level fields the wire candidate
    // carries, keyed by volume id.
    let mut provider_issues = Vec::with_capacity(rows.len());
    let mut row_extras = std::collections::HashMap::with_capacity(rows.len());
    for row in rows {
        let Some(obj) = row.as_object() else { continue };
        let Some(id) = python_int(obj.get("id")) else {
            continue;
        };
        let Some(name) = python_str(obj.get("name")) else {
            continue;
        };
        row_extras.insert(
            id,
            (
                coerce_provider_int(obj.get("count_of_issues")),
                provider_string(obj.get("site_detail_url")),
                provider_image_url(obj.get("image")),
            ),
        );
        provider_issues.push(crate::comicvine_matching::ProviderIssue {
            comicvine_issue_id: 0, // Not used for volume-level matching
            comicvine_volume_id: id,
            volume_name: name,
            publisher: publisher_name(obj.get("publisher")),
            start_year: coerce_provider_int(obj.get("start_year")),
            issue_number: None,
            issue_name: None,
            aliases: string_list(obj.get("aliases")),
        });
    }

    let mut candidates: Vec<ComicVineVolumeCandidate> = match &context {
        Some(context) => {
            let match_issue = MatchIssue {
                issue_id: context
                    .origin_issue_id
                    .or_else(|| context.issues.first().map(|(id, _)| *id))
                    .unwrap_or(0),
                series_name: context.thread_title.clone(),
                issue_number: context
                    .origin_issue_number
                    .clone()
                    .or_else(|| context.issues.first().map(|(_, n)| n.clone()))
                    .unwrap_or_default(),
                publisher: context.publisher.clone(),
                start_year: context.start_year,
                volume_hint_ids: context.volume_hint_ids.clone(),
                aliases: context.aliases.clone(),
                source_volume_ids: context.source_volume_ids.clone(),
            };
            crate::comicvine_matching::discover_volume_candidates(&match_issue, &provider_issues)
                .into_iter()
                .map(|vc| {
                    let extras = row_extras.get(&vc.comicvine_volume_id).cloned().unwrap_or((None, None, None));
                    ComicVineVolumeCandidate {
                        comicvine_volume_id: vc.comicvine_volume_id,
                        name: vc.volume_name,
                        publisher: vc.publisher,
                        start_year: vc.start_year,
                        issue_count: extras.0,
                        site_detail_url: extras.1,
                        image_url: extras.2,
                        score: candidate_score(vc.score),
                        evidence: vc
                            .evidence
                            .into_iter()
                            .map(|e| ComicVineMatchEvidence {
                                evidence_type: categorize_evidence(&e),
                                description: e,
                            })
                            .collect(),
                    }
                })
                .collect()
        }
        None => rows
            .iter()
            .filter_map(search_result)
            .map(|r| ComicVineVolumeCandidate {
                comicvine_volume_id: r.comicvine_volume_id,
                name: r.name,
                publisher: r.publisher,
                start_year: r.start_year,
                issue_count: r.issue_count,
                site_detail_url: r.site_detail_url,
                image_url: r.image_url,
                score: 0.0,
                evidence: Vec::new(),
            })
            .collect(),
    };

    let total = coerce_provider_i64(payload.get("number_of_total_results"))
        .unwrap_or(candidates.len() as i64);
    let loaded = i64::from(offset) + candidates.len() as i64;
    let has_more = loaded < total;
    let (reason, next_steps) = if candidates.is_empty() {
        let reason = match &context {
            Some(context) => format!(
                "No candidate matched '{}' closely enough to rank.",
                context.thread_title
            ),
            None => format!("No ComicVine volume matched '{}'.", query.q.trim()),
        };
        (Some(reason), no_match_next_steps())
    } else {
        (None, Vec::new())
    };
    let summary = ComicVineSearchSummary::for_candidates(&candidates);
    Ok(Json(ComicVineExplainableSearchResponse {
        query: query.q,
        candidates,
        total_available: Some(total),
        offset,
        limit,
        has_more,
        next_offset: has_more.then_some(loaded),
        used_thread_context,
        reason,
        next_steps,
        summary,
    }))
}

