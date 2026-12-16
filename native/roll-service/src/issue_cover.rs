//! One cover resolution path shared by every surface (#6195).
//!
//! A ComicVine-mapped comic keeps its art in the canonical
//! `external_identities.metadata_json` row. Roll candidates, the issue-card
//! batch, the plan reader and the detail view all read that same row; no
//! surface owns a private cover column and no Rust endpoint proxies image
//! bytes. Adoption-created mappings used to insert an empty metadata object,
//! so the art only appeared after a detail-open hydration wrote `primary_image`.
//! This module centralises the extraction so a cover resolved once is visible
//! everywhere immediately.
//!
//! The adoption commit itself returns its durable receipt promptly (#7110):
//! it performs no ComicVine work after the transaction commits. A slow or
//! failing provider can therefore never turn a committed adoption into a
//! lost, timed-out response. Covers an adoption left missing fill in through
//! the existing issue-specific metadata repair (`metadata:refresh` / Retry),
//! which writes the same canonical row; missing covers never block reading.

/// Bounded reader-owned cover pool for the ambient gallery (#6863).
pub(crate) mod ambient_pool;

use crate::{
    auth::AuthenticatedUser,
    comicvine_limits::ComicVineLimits,
    comicvine_provider,
    issue_identity::{
        cbl_adoption_commit, CblAdoptionCommitRequest, CblAdoptionCommitResponseWire,
    },
    outbound::OutboundHttp,
    AppState,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde_json::{json, Value};
use std::sync::Arc;

/// Provider image variants in the exact precedence used by every projection.
pub(crate) const COVER_SIZES: [&str; 9] = [
    "original_url",
    "super_url",
    "screen_large_url",
    "medium_url",
    "screen_url",
    "small_url",
    "thumb_url",
    "tiny_url",
    "icon_url",
];

/// Upper bound on issues hydrated in one bounded cover batch. CBL sources cap
/// at 2000 entries; the bound prevents unbounded allocation or provider work
/// from a request-supplied selection.
const MAX_HYDRATION_ISSUES: usize = 2000;
/// One provider page per chunk keeps filter URLs and response bodies bounded.
const COVER_ID_CHUNK: usize = 100;

fn nonempty(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// Extract the single canonical provider cover URL from a stored identity's
/// metadata. The order matches the SQL projection below exactly, so a cover
/// resolved on one surface is the cover every other surface renders.
pub(crate) fn cover_from_metadata(metadata: &Value) -> Option<&str> {
    for key in ["image_url", "primary_image"] {
        if let Some(found) = metadata.get(key).and_then(nonempty) {
            return Some(found);
        }
    }
    if let Some(image) = metadata.get("image").and_then(Value::as_object) {
        for key in COVER_SIZES {
            if let Some(found) = image.get(key).and_then(nonempty) {
                return Some(found);
            }
        }
    }
    let raw = metadata.get("raw_provider_payload");
    if let Some(image) = raw.and_then(|r| r.get("image")).and_then(Value::as_object) {
        for key in COVER_SIZES {
            if let Some(found) = image.get(key).and_then(nonempty) {
                return Some(found);
            }
        }
    }
    for key in ["image_url", "primary_image"] {
        if let Some(found) = raw.and_then(|r| r.get(key)).and_then(nonempty) {
            return Some(found);
        }
    }
    metadata.get("cover_image_url").and_then(nonempty)
}

/// The SQL form of [`cover_from_metadata`] for one `metadata_json` expression.
/// It uses no bind parameters, so callers may embed it in their own queries
/// without renumbering placeholders.
pub(crate) fn cover_sql(metadata: &str) -> String {
    let mut parts = Vec::with_capacity(2 + COVER_SIZES.len() * 2 + 3);
    for key in ["image_url", "primary_image"] {
        parts.push(format!("NULLIF(BTRIM({metadata}->>'{key}'), '')"));
    }
    for key in COVER_SIZES {
        parts.push(format!("NULLIF(BTRIM({metadata}#>>'{{image,{key}}}'), '')"));
    }
    for key in COVER_SIZES {
        parts.push(format!(
            "NULLIF(BTRIM({metadata}#>>'{{raw_provider_payload,image,{key}}}'), '')"
        ));
    }
    for key in ["image_url", "primary_image"] {
        parts.push(format!(
            "NULLIF(BTRIM({metadata}#>>'{{raw_provider_payload,{key}}}'), '')"
        ));
    }
    parts.push(format!("NULLIF(BTRIM({metadata}->>'cover_image_url'), '')"));
    format!("COALESCE(\n    {}\n  )", parts.join(",\n    "))
}

/// Extract an identity metadata patch carrying only the cover. A null or
/// absent provider image produces no patch, so a jsonb merge can never erase
/// artwork already stored for the identity.
pub(crate) fn cover_patch_from_provider_row(row: &Value) -> Option<Value> {
    let image = row.get("image").and_then(Value::as_object)?;
    let cover = COVER_SIZES
        .iter()
        .filter_map(|key| image.get(*key).and_then(nonempty))
        .next()?;
    Some(json!({"primary_image": cover}))
}

/// Bounded, deduplicated chunks of ComicVine issue ids for one batched filter.
pub(crate) fn cover_id_chunks(ids: &[String]) -> Vec<Vec<String>> {
    let mut clean: Vec<String> = Vec::new();
    for id in ids {
        let trimmed = id.trim();
        if trimmed.is_empty()
            || trimmed.len() > 100
            || !trimmed.bytes().all(|byte| byte.is_ascii_digit())
            || clean.iter().any(|seen| seen == trimmed)
        {
            continue;
        }
        clean.push(trimmed.to_owned());
        if clean.len() >= MAX_HYDRATION_ISSUES {
            break;
        }
    }
    clean
        .chunks(COVER_ID_CHUNK)
        .map(|chunk| chunk.to_vec())
        .collect()
}

/// Fetch cover patches for exact ComicVine issue ids through the shared
/// provider limits. One request per bounded chunk; a failure leaves other
/// chunks free to succeed because hydration is best effort.
pub(crate) async fn fetch_cover_patches(
    limits: &ComicVineLimits,
    outbound: &Arc<dyn OutboundHttp>,
    ids: &[String],
) -> Vec<(String, Value)> {
    let Some(api_key) = comicvine_provider::provider_api_key() else {
        return Vec::new();
    };
    let mut patches = Vec::new();
    for chunk in cover_id_chunks(ids) {
        let query = format!("&filter=id:{}&field_list=id,image", chunk.join("|"));
        let payload = match limits.call(outbound, "issues", &query, &api_key).await {
            Ok(payload) => payload,
            Err(_) => continue,
        };
        let Some(rows) = payload.get("results").and_then(Value::as_array) else {
            continue;
        };
        for row in rows {
            let Some(id) = row
                .get("id")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
            else {
                continue;
            };
            let id = id.to_string();
            if !chunk.contains(&id) {
                continue;
            }
            if let Some(patch) = cover_patch_from_provider_row(row) {
                patches.push((id, patch));
            }
        }
    }
    patches
}

type CommitResult =
    Result<(StatusCode, Json<CblAdoptionCommitResponseWire>), (StatusCode, Json<Value>)>;

/// Commit a CBL adoption plan as a new Reading Plan.
///
/// Returns the durable receipt as soon as the canonical transaction commits
/// (#7110). No ComicVine work runs on this response path, so a slow or
/// failing provider can never delay or lose a committed adoption; covers an
/// adoption left missing are filled by the existing exact-issue metadata
/// repair. The wire contract, status codes and error body come from the
/// existing handler unchanged.
#[utoipa::path(
    post,
    path = "/api/v2/reading-lists/{list_id}/adoption-commits",
    tag = "issue-identity",
    operation_id = "cbl_adoption_commit",
    params(("list_id" = i32, Path, description = "CBL source list identifier")),
    request_body = CblAdoptionCommitRequest,
    responses(
        (status = 201, description = "Reading Plan created with adopted CBL issues", body = CblAdoptionCommitResponseWire),
        (status = 409, description = "Stale source fingerprint"),
        (status = 422, description = "Request failed validation"),
        (status = 503, description = "Database temporarily unavailable"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn cbl_adoption_commit_with_cover(
    State(state): State<Arc<AppState>>,
    auth: AuthenticatedUser,
    Path(list_id): Path<i32>,
    Json(request): Json<CblAdoptionCommitRequest>,
) -> CommitResult {
    cbl_adoption_commit(State(state), auth, Path(list_id), Json(request)).await
}

/// The v2 adoption commit, registered from the handler that serves it.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(cbl_adoption_commit_with_cover))
}

#[cfg(test)]
mod tests;
