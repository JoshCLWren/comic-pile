//! Pasted-URL resolution for the explainable search (#6348).
//!
//! Split out of `explain.rs` to keep both modules within the file-size
//! budget. A pasted ComicVine volume or issue URL resolves directly to its
//! volume and returns it as the single candidate with URL evidence.

use axum::Json;

use super::explain::{
    ComicVineExplainableSearchResponse, ComicVineMatchEvidence, ComicVineSearchSummary,
    ComicVineVolumeCandidate, ExplainableSearchQuery,
};
use super::{
    parse_comicvine_url, provider_key, provider_volume, resolved_issue, resolved_volume,
    ParsedResource,
};
use crate::{ApiError, AppState};

/// A pasted ComicVine URL short-circuits text search: resolve the link to its
/// volume and return it as the single candidate with URL evidence.
async fn url_candidate_response(
    state: &std::sync::Arc<AppState>,
    query: ExplainableSearchQuery,
    parsed: ParsedResource,
    used_thread_context: bool,
) -> Result<Json<ComicVineExplainableSearchResponse>, ApiError> {
    let (limit, offset) = (query.limit, query.offset);
    let unresolved = |reason: String, next_steps: Vec<String>| {
        ComicVineExplainableSearchResponse::empty(
            query.q.clone(),
            offset,
            limit,
            used_thread_context,
            Some(reason),
            next_steps,
        )
    };
    let Some(key) = provider_key() else {
        return Ok(Json(unresolved(
            "ComicVine is not configured on this server, so a pasted ComicVine link cannot be resolved.".to_string(),
            vec![
                "Ask the site operator to configure the ComicVine provider".to_string(),
                "Search by series title instead".to_string(),
            ],
        )));
    };
    let volume_id = match parsed {
        ParsedResource::Volume(id) => id,
        ParsedResource::Issue(id) => {
            let payload = state
                .comicvine_limits
                .call(
                    &state.outbound,
                    &format!("issue/4000-{id}"),
                    &format!("&field_list={}", crate::comicvine_provider::FIELDS),
                    &key,
                )
                .await
                .map_err(|failure| {
                    tracing::warn!(?failure, "comicvine issue lookup failed");
                    ApiError::Internal("Internal server error".to_owned())
                })?;
            match payload
                .get("results")
                .and_then(|results| resolved_issue(results, id))
                .and_then(|issue| issue.volume_id)
            {
                Some(volume_id) => volume_id,
                None => {
                    return Ok(Json(unresolved(
                        format!("ComicVine issue 4000-{id} did not resolve to a volume."),
                        vec![
                            "Check the link points to a ComicVine issue".to_string(),
                            "Search by series title instead".to_string(),
                        ],
                    )))
                }
            }
        }
    };
    let payload = provider_volume(state, volume_id, &key)
        .await
        .map_err(|failure| {
            tracing::warn!(?failure, volume_id, "comicvine volume lookup failed");
            ApiError::Internal("Internal server error".to_owned())
        })?;
    let Some(volume) = resolved_volume(&payload, volume_id) else {
        return Ok(Json(unresolved(
            format!("ComicVine volume 4050-{volume_id} could not be read."),
            vec![
                "Check the link points to a published ComicVine volume".to_string(),
                "Search by series title instead".to_string(),
            ],
        )));
    };
    let evidence = match parsed {
        ParsedResource::Issue(id) => format!(
            "Pasted ComicVine issue URL resolves to volume 4050-{volume_id} (issue 4000-{id})"
        ),
        ParsedResource::Volume(_) => {
            format!("Pasted ComicVine volume URL (4050-{volume_id})")
        }
    };
    let candidate = ComicVineVolumeCandidate {
        comicvine_volume_id: volume.comicvine_volume_id,
        name: volume.name,
        publisher: volume.publisher,
        start_year: volume.start_year,
        issue_count: volume.issue_count,
        site_detail_url: volume.site_detail_url,
        image_url: volume.image_url,
        score: 1.0,
        evidence: vec![ComicVineMatchEvidence {
            evidence_type: "url".to_string(),
            description: evidence,
        }],
    };
    Ok(Json(ComicVineExplainableSearchResponse {
        query: query.q,
        total_available: Some(1),
        offset,
        limit,
        has_more: false,
        next_offset: None,
        used_thread_context,
        reason: None,
        next_steps: Vec::new(),
        summary: ComicVineSearchSummary::for_candidates(std::slice::from_ref(&candidate)),
        candidates: vec![candidate],
    }))
}
