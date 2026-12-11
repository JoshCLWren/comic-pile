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

fn normalized_name_key(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    let items: Vec<String> = match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        Some(Value::String(text)) => text
            .split(['\n', '\r', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    };
    let mut seen = HashSet::new();
    items.into_iter()
        .filter(|item| seen.insert(item.to_lowercase()))
        .take(20)
        .collect()
}

/// Publisher from a series-identity metadata document: either a bare string
/// or an object with a `name` key (both shapes occur in the wild).
fn series_doc_publisher(doc: &Value) -> Option<String> {
    match doc.get("publisher") {
        Some(Value::String(name)) => {
            let trimmed = name.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Some(Value::Object(_)) => doc
            .get("publisher")
            .and_then(|p| python_str(p.get("name")))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
        _ => None,
    }
}

fn series_doc_start_year(doc: &Value) -> Option<i32> {
    match doc.get("start_year")? {
        Value::Number(n) => n.as_i64().and_then(|y| i32::try_from(y).ok()).filter(|y| (1000..=9999).contains(y)),
        Value::String(text) => {
            let trimmed = text.trim();
            (trimmed.len() == 4 && trimmed.bytes().all(|b| b.is_ascii_digit()))
                .then(|| trimmed.parse::<i32>().ok())?
        }
        _ => None,
    }
}

/// Load the local thread context used to rank candidates.
///
/// Returns `Ok(None)` when neither a thread id nor an origin issue is given.
/// Database failures propagate as 500s; an origin issue that does not exist or
/// belongs to another reader is a 404, matching the issue-mapping endpoints.
async fn load_thread_context(
    state: &AppState,
    user: &AuthenticatedUser,
    thread_id: Option<i32>,
    origin_issue_id: Option<i32>,
) -> Result<Option<ThreadContext>, ApiError> {
    if thread_id.is_none() && origin_issue_id.is_none() {
        return Ok(None);
    }
    let user_id = user.id();
    let connection = db::checkout(state).await?;

    let mut origin: Option<(i32, String)> = None;
    if let Some(origin_id) = origin_issue_id {
        let row = connection
            .query_opt(
                "SELECT i.thread_id, i.issue_number FROM issues i \
                 JOIN threads t ON t.id = i.thread_id \
                 WHERE i.id = $1 AND t.user_id = $2",
                &[&origin_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        let Some(row) = row else {
            return Err(not_found(format!("Issue {origin_id} not found")));
        };
        let origin_thread: i32 = row.get(0);
        if let Some(requested) = thread_id {
            if requested != origin_thread {
                return Err(unprocessable(
                    "origin issue does not belong to the requested thread",
                ));
            }
        }
        origin = Some((origin_id, row.get(1)));
    }

    let effective_thread = match (thread_id, origin.as_ref().map(|_| ()).is_some()) {
        (Some(id), _) => id,
        (None, true) => {
            let row = connection
                .query_one(
                    "SELECT thread_id FROM issues WHERE id = $1",
                    &[&origin_issue_id.unwrap_or_default()],
                )
                .await
                .map_err(db::query_error)?;
            row.get(0)
        }
        (None, false) => unreachable!("checked above"),
    };

    let thread_row = connection
        .query_opt(
            "SELECT title FROM threads WHERE id = $1 AND user_id = $2",
            &[&effective_thread, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(thread_row) = thread_row else {
        return Err(not_found(format!("Thread {effective_thread} not found")));
    };
    let thread_title: String = thread_row.get(0);

    let issue_rows = connection
        .query(
            "SELECT id, issue_number FROM issues WHERE thread_id = $1 ORDER BY position, id",
            &[&effective_thread],
        )
        .await
        .map_err(db::query_error)?;
    let issues: Vec<(i32, String)> = issue_rows
        .iter()
        .map(|row| (row.get::<_, i32>(0), row.get::<_, String>(1)))
        .collect();

    // Confirmed series mapping documents: publisher, start year, the mapping's
    // own volume id, and any aliases the provider stored on the identity.
    let series_docs = connection
        .query(
            "SELECT ei.external_id, ei.metadata_json::text FROM thread_external_series_mappings m \
             JOIN external_identities ei ON ei.id = m.external_identity_id \
             WHERE m.thread_id = $1 AND m.status = 'confirmed' \
               AND ei.entity_type = 'series' AND ei.provider = 'comicvine' \
             ORDER BY m.confidence DESC NULLS LAST, ei.id",
            &[&effective_thread],
        )
        .await
        .map_err(db::query_error)?;
    let mut publisher = None;
    let mut start_year = None;
    let mut aliases: Vec<String> = Vec::new();
    let mut volume_hint_ids: Vec<i32> = Vec::new();
    for row in &series_docs {
        let external_id: String = row.get(0);
        if let Ok(id) = external_id.trim().parse::<i32>() {
            if id > 0 {
                volume_hint_ids.push(id);
            }
        }
        let doc: Value = match serde_json::from_str(&row.get::<_, String>(1)) {
            Ok(doc) => doc,
            Err(_) => continue,
        };
        if publisher.is_none() {
            publisher = series_doc_publisher(&doc);
        }
        if start_year.is_none() {
            start_year = series_doc_start_year(&doc);
        }
        for alias in string_list(doc.get("aliases")) {
            if !aliases.iter().any(|a| a.eq_ignore_ascii_case(&alias)) {
                aliases.push(alias);
            }
        }
    }

    // Confirmed sibling issues: their hydrated issue identities carry the
    // volume id under `metadata_json -> 'volume' ->> 'id'`.
    let sibling_rows = connection
        .query(
            "SELECT DISTINCT (ei.metadata_json::jsonb -> 'volume' ->> 'id') AS vid \
             FROM issues i \
             JOIN issue_external_identity_mappings m ON m.issue_id = i.id AND m.status = 'confirmed' \
             JOIN external_identities ei ON ei.id = m.external_identity_id \
                AND ei.provider = 'comicvine' AND ei.entity_type = 'issue' \
             WHERE i.thread_id = $1 AND i.id <> COALESCE($2, -1) \
               AND ei.metadata_json::jsonb -> 'volume' ->> 'id' ~ '^[0-9]{1,10}$'",
            &[&effective_thread, &origin_issue_id],
        )
        .await
        .map_err(db::query_error)?;
    for row in sibling_rows {
        let vid: String = row.get(0);
        if let Ok(id) = vid.parse::<i32>() {
            if id > 0 && !volume_hint_ids.contains(&id) {
                volume_hint_ids.push(id);
            }
        }
    }

    // CBL sources record how the same provider series is named across the
    // community's reading lists. Entries sharing a series identity are the
    // same volume, so their distinct names are real aliases, and their series
    // identities are candidate volume ids for this local series.
    let seed_names: Vec<String> = std::iter::once(thread_title.clone())
        .chain(aliases.iter().cloned())
        .map(|name| normalized_name_key(&name))
        .filter(|name| name.len() >= 3)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut source_volume_ids: Vec<i32> = Vec::new();
    if !seed_names.is_empty() {
        let alias_rows = connection
            .query(
                "SELECT DISTINCT btrim(other.series_name) \
                 FROM cbl_source_entries seed \
                 JOIN cbl_source_entries other \
                   ON other.external_series_identity_id = seed.external_series_identity_id \
                 WHERE seed.external_series_identity_id IS NOT NULL \
                   AND lower(btrim(seed.series_name)) = ANY($1) \
                 LIMIT 100",
                &[&seed_names],
            )
            .await
            .map_err(db::query_error)?;
        for row in alias_rows {
            let alias: String = row.get(0);
            let trimmed = alias.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !aliases.iter().any(|a| a.eq_ignore_ascii_case(trimmed))
                && !trimmed.eq_ignore_ascii_case(thread_title.trim())
                && aliases.len() < 20
            {
                aliases.push(trimmed.to_owned());
            }
        }
        let vol_rows = connection
            .query(
                "SELECT DISTINCT ei.external_id \
                 FROM cbl_source_entries cse \
                 JOIN external_identities ei ON ei.id = cse.external_series_identity_id \
                 WHERE ei.provider = 'comicvine' AND ei.entity_type = 'series' \
                   AND lower(btrim(cse.series_name)) = ANY($1) \
                 LIMIT 100",
                &[&seed_names],
            )
            .await
            .map_err(db::query_error)?;
        for row in vol_rows {
            let external_id: String = row.get(0);
            if let Ok(id) = external_id.trim().parse::<i32>() {
                if id > 0 && !source_volume_ids.contains(&id) {
                    source_volume_ids.push(id);
                }
            }
        }
    }

    let origin_issue_id = origin.as_ref().map(|(id, _)| *id);
    let origin_issue_number = origin.map(|(_, number)| number);
    Ok(Some(ThreadContext {
        thread_title,
        issues,
        origin_issue_number,
        origin_issue_id,
        publisher,
        start_year,
        aliases,
        volume_hint_ids,
        source_volume_ids,
    }))
}
