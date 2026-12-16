//! One cover resolution path shared by every surface (#6195).
//!
//! A ComicVine-mapped comic keeps its art in the canonical
//! `external_identities.metadata_json` row. Roll candidates, the issue-card
//! batch, the plan reader and the detail view all read that same row; no
//! surface owns a private cover column and no Rust endpoint proxies image
//! bytes. Adoption-created mappings used to insert an empty metadata object,
//! so the art only appeared after a detail-open hydration wrote `primary_image`.
//! This module centralises both the extraction and the post-adoption hydration
//! so a cover resolved once is visible everywhere immediately.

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
use std::{sync::Arc, time::Duration};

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

/// Upper bound on issues hydrated for one adoption commit. CBL sources cap at
/// 2000 entries; the bound prevents unbounded allocation or provider work from
/// a request-supplied selection.
const MAX_HYDRATION_ISSUES: usize = 2000;
/// One provider page per chunk keeps filter URLs and response bodies bounded.
const COVER_ID_CHUNK: usize = 100;
/// Hydration is best effort and must not extend the commit's browser deadline.
const HYDRATION_BUDGET: Duration = Duration::from_secs(4);

fn nonempty(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// The scheme of an absolute URL, mirroring the frontend guard: ASCII letters
/// followed by letters/digits/`+`/`-`/`.` and then `:`. A value with no such
/// prefix is a relative path, never a scheme.
fn url_scheme(url: &str) -> Option<&str> {
    let mut chars = url.char_indices();
    let (_, first) = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    for (index, ch) in chars {
        if ch == ':' {
            return Some(&url[..index]);
        }
        if !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')) {
            return None;
        }
    }
    None
}

/// Whether a stored cover URL may leave the server for the browser to load
/// (#7128). Only `http(s)`, `blob:`, intended `data:image/…`, and relative
/// paths qualify; a `file:///…` (or any other scheme) value is treated as
/// missing art so the client never attempts a blocked local-file load.
///
/// The rule mirrors `isSafeCoverUrl` on the frontend exactly, so the server
/// never emits a value the client then drops: control characters/DEL are
/// rejected anywhere, whitespace is rejected for `http(s)`/`blob:`/relative
/// values but allowed inside an image `data:` payload (an inline SVG), and a
/// `data:` value must carry a `;` or `,` delimiter after the image subtype
/// (a bare `data:image/png` is rejected on every side).
pub(crate) fn is_safe_cover_url(value: &str) -> bool {
    let url = value.trim();
    if url.is_empty() || url.bytes().any(|byte| byte <= 0x1f || byte == 0x7f) {
        return false;
    }
    match url_scheme(url) {
        None => !url.starts_with('\\') && !url.chars().any(char::is_whitespace),
        Some(scheme) => match scheme.to_ascii_lowercase().as_str() {
            "http" | "https" | "blob" => !url.chars().any(char::is_whitespace),
            "data" => {
                let rest = url[scheme.len() + 1..].to_ascii_lowercase();
                let Some(subtype) = rest.strip_prefix("image/") else {
                    return false;
                };
                // Require the delimiter the frontend and SQL guards require:
                // spaces are allowed only inside the payload after it, never
                // inside the subtype itself (the byte check below rejects a
                // space in the subtype).
                let Some(end) = subtype.find([';', ',']) else {
                    return false;
                };
                let mime = &subtype[..end];
                !mime.is_empty()
                    && mime
                        .bytes()
                        .next()
                        .map(|byte| byte.is_ascii_alphanumeric())
                        .unwrap_or(false)
                    && mime.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'-')
                    })
            }
            _ => false,
        },
    }
}

/// Whether a stored provider link may be emitted as a clickable anchor
/// (#7128): `http(s)` only, plus same-origin relative paths. A `file:///…`
/// or script-bearing value is dropped instead of linked.
pub(crate) fn is_safe_external_link(value: &str) -> bool {
    let url = value.trim();
    if url.is_empty() || url.bytes().any(|byte| byte <= b' ' || byte == 0x7f) {
        return false;
    }
    match url_scheme(url) {
        None => !url.starts_with('\\'),
        Some(scheme) => matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https"),
    }
}

fn nonempty_safe(value: &Value) -> Option<&str> {
    nonempty(value).filter(|candidate| is_safe_cover_url(candidate))
}

/// [`Option<String>`] form of [`is_safe_external_link`] for wire projections.
pub(crate) fn safe_external_link(value: Option<String>) -> Option<String> {
    value.filter(|url| is_safe_external_link(url))
}

/// Extract the single canonical provider cover URL from a stored identity's
/// metadata. The order matches the SQL projection below exactly, so a cover
/// resolved on one surface is the cover every other surface renders.
pub(crate) fn cover_from_metadata(metadata: &Value) -> Option<&str> {
    for key in ["image_url", "primary_image"] {
        if let Some(found) = metadata.get(key).and_then(nonempty_safe) {
            return Some(found);
        }
    }
    if let Some(image) = metadata.get("image").and_then(Value::as_object) {
        for key in COVER_SIZES {
            if let Some(found) = image.get(key).and_then(nonempty_safe) {
                return Some(found);
            }
        }
    }
    let raw = metadata.get("raw_provider_payload");
    if let Some(image) = raw.and_then(|r| r.get("image")).and_then(Value::as_object) {
        for key in COVER_SIZES {
            if let Some(found) = image.get(key).and_then(nonempty_safe) {
                return Some(found);
            }
        }
    }
    for key in ["image_url", "primary_image"] {
        if let Some(found) = raw.and_then(|r| r.get(key)).and_then(nonempty_safe) {
            return Some(found);
        }
    }
    metadata.get("cover_image_url").and_then(nonempty_safe)
}

/// SQL guard predicate for one already-extracted cover candidate (`candidate`
/// is the `unnest` output column in [`cover_sql`]). It mirrors
/// [`is_safe_cover_url`] / frontend `isSafeCoverUrl` exactly: an absolute URL
/// passes only for `http(s):`, `blob:`, or an image `data:` type carrying a
/// `;`/`,` delimiter after the subtype; anything without a scheme is a
/// relative path and passes unless it carries whitespace/control characters
/// (POSIX classes, no backslash escapes, so the literal is valid under any
/// string-literal setting) or starts with a backslash. Whitespace is rejected
/// for every form except inside a `data:` payload, and control characters
/// are rejected everywhere, so no value passes SQL that the client drops.
///
/// The `~*` operators are already case-insensitive, so patterns carry no
/// redundant `(?i)` prefix, matching every other pattern in this file.
const SAFE_COVER_SQL_PREDICATE: &str = "(\
    (candidate ~* '^https?://' AND candidate !~ '[[:space:][:cntrl:]]') \
    OR (candidate ~* '^blob:' AND candidate !~ '[[:space:][:cntrl:]]') \
    OR (candidate ~* '^data:image/[a-z0-9][a-z0-9.+-]*[;,]' \
        AND candidate !~ '[[:cntrl:]]') \
    OR (candidate !~* '^[a-z][a-z0-9+.-]*:' \
        AND candidate !~ '[[:space:][:cntrl:]]' \
        AND left(candidate, 1) <> chr(92)))";

/// The SQL form of [`cover_from_metadata`] for one `metadata_json` expression.
/// It uses no bind parameters, so callers may embed it in their own queries
/// without renumbering placeholders.
///
/// Each precedence candidate is extracted exactly once into the `ARRAY`;
/// the safe-scheme guard ([`SAFE_COVER_SQL_PREDICATE`]) then reads the single
/// extracted `candidate` value instead of repeating the JSON path about six
/// times per candidate. `WITH ORDINALITY` preserves the extraction
/// precedence, so the first candidate passing the guard wins exactly as the
/// Rust extraction and the previous `COALESCE` of per-candidate guards did,
/// and an unsafe first candidate still falls through to the next safe one
/// (#7128).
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
    format!(
        "(SELECT candidate FROM unnest(ARRAY[{}]) \
         WITH ORDINALITY AS u(candidate, ord) \
         WHERE {SAFE_COVER_SQL_PREDICATE} ORDER BY ord LIMIT 1)",
        parts.join(", ")
    )
}

/// Extract an identity metadata patch carrying only the cover. A null or
/// absent provider image produces no patch, so a jsonb merge can never erase
/// artwork already stored for the identity.
pub(crate) fn cover_patch_from_provider_row(row: &Value) -> Option<Value> {
    let image = row.get("image").and_then(Value::as_object)?;
    let cover = COVER_SIZES
        .iter()
        .filter_map(|key| image.get(*key).and_then(nonempty_safe))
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

/// Issue ids a committed adoption actually adopted, from the durable
/// `selections` object returned by the canonical commit handler.
pub(crate) fn adopted_issue_ids(selections: Option<&Value>) -> Vec<i32> {
    let Some(values) = selections
        .and_then(|s| s.get("adopted_issue_ids"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut ids = Vec::with_capacity(values.len().min(MAX_HYDRATION_ISSUES));
    for value in values {
        if let Some(id) = value
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .filter(|id| *id > 0)
        {
            if !ids.contains(&id) {
                ids.push(id);
            }
            if ids.len() == MAX_HYDRATION_ISSUES {
                break;
            }
        }
    }
    ids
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

/// Hydrate the shared cover metadata for issues a reader just adopted.
///
/// The identity lookup and metadata write are both set-based; there is no SQL
/// inside a loop and no provider call from a read projection. Identities that
/// already carry a cover are left untouched, so a re-adoption or a manual
/// correction is never overwritten by a sparser roster answer.
pub(crate) async fn hydrate_adopted_covers(state: &Arc<AppState>, user_id: i32, issue_ids: &[i32]) {
    if issue_ids.is_empty() {
        return;
    }
    let mut bounded: Vec<i32> = Vec::with_capacity(issue_ids.len().min(MAX_HYDRATION_ISSUES));
    for &id in issue_ids {
        if id > 0 && !bounded.contains(&id) {
            bounded.push(id);
            if bounded.len() == MAX_HYDRATION_ISSUES {
                break;
            }
        }
    }
    let conn = match crate::db::checkout(state).await {
        Ok(conn) => conn,
        Err(_) => return,
    };
    // Newly imported rows can outnumber the planner's last statistics by
    // thousands. Resolve ownership and confirmed mappings once before looking
    // up images, so a poor join order cannot rescan the reader's issue set
    // for each candidate identity after the receipt has committed.
    let rows = match conn
        .query(
            "WITH owned AS MATERIALIZED (
                 SELECT i.id FROM issues i
                 JOIN threads t ON t.id=i.thread_id
                 WHERE t.user_id=$1 AND i.id=ANY($2::int[])
             ), mapped AS MATERIALIZED (
                 SELECT DISTINCT m.external_identity_id
                 FROM issue_external_identity_mappings m
                 JOIN owned ON owned.id=m.issue_id
                 WHERE m.status='confirmed'
             )
             SELECT DISTINCT ei.external_id
             FROM external_identities ei
             WHERE ei.id = ANY(ARRAY(SELECT external_identity_id FROM mapped))
               AND ei.provider='comicvine' AND ei.entity_type='issue'
               AND COALESCE(ei.metadata_json::jsonb->>'primary_image', '')=''",
            &[&user_id, &bounded],
        )
        .await
    {
        Ok(rows) => rows,
        Err(_) => return,
    };
    let external_ids: Vec<String> = rows
        .into_iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    if external_ids.is_empty() {
        return;
    }
    let patches = match tokio::time::timeout(
        HYDRATION_BUDGET,
        fetch_cover_patches(&state.comicvine_limits, &state.outbound, &external_ids),
    )
    .await
    {
        Ok(patches) => patches,
        Err(_) => return,
    };
    if patches.is_empty() {
        return;
    }
    let mut ids = Vec::with_capacity(patches.len());
    let mut jsons = Vec::with_capacity(patches.len());
    for (id, patch) in patches {
        if let Ok(text) = serde_json::to_string(&patch) {
            ids.push(id);
            jsons.push(text);
        }
    }
    // Held identity row lock is short: one statement for the whole adoption.
    let _ = conn
        .execute(
            "UPDATE external_identities e
             SET metadata_json = (COALESCE(e.metadata_json::jsonb, '{}'::jsonb)
                                  || p.patch::jsonb)::json,
                 updated_at = NOW()
             FROM unnest($1::text[], $2::text[]) AS p(external_id, patch)
             WHERE e.provider='comicvine' AND e.entity_type='issue'
               AND e.external_id=p.external_id
               AND COALESCE(e.metadata_json::jsonb->>'primary_image', '')=''",
            &[&ids, &jsons],
        )
        .await;
}

type CommitResult =
    Result<(StatusCode, Json<CblAdoptionCommitResponseWire>), (StatusCode, Json<Value>)>;

/// Commit a CBL adoption plan as a new Reading Plan.
///
/// Runs the canonical post-commit cover hydration. The wire contract, status
/// codes and error body come from the existing handler; a provider failure
/// can only leave the mapping as it was before this change.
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
    let result =
        cbl_adoption_commit(State(state.clone()), auth, Path(list_id), Json(request)).await;
    if let Ok((_, response)) = &result {
        hydrate_adopted_covers(
            &state,
            auth.id(),
            &adopted_issue_ids(response.selections.as_ref()),
        )
        .await;
    }
    result
}

/// The v2 adoption commit, registered from the handler that serves it.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(cbl_adoption_commit_with_cover))
}

#[cfg(test)]
mod tests;
