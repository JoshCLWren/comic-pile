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
        cbl_adoption_commit, cbl_targeted_adoption_commit, CblAdoptionCommitRequest,
        CblAdoptionCommitResponseWire,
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
    let rows = match conn
        .query(
            "SELECT DISTINCT ei.external_id
             FROM issues i
             JOIN threads t ON t.id=i.thread_id
             JOIN issue_external_identity_mappings m
               ON m.issue_id=i.id AND m.status='confirmed'
             JOIN external_identities ei
               ON ei.id=m.external_identity_id AND ei.provider='comicvine'
              AND ei.entity_type='issue'
             WHERE t.user_id=$1 AND i.id=ANY($2::int[])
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

/// Adoption commit with the canonical post-commit cover hydration. The wire
/// contract, status codes and error body come from the existing handler; a
/// provider failure can only leave the mapping as it was before this change.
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

/// Targeted adoption commit with the same shared cover hydration.
pub async fn cbl_targeted_adoption_commit_with_cover(
    State(state): State<Arc<AppState>>,
    auth: AuthenticatedUser,
    Path((list_id, plan_id)): Path<(i32, i32)>,
    Json(request): Json<CblAdoptionCommitRequest>,
) -> CommitResult {
    let result = cbl_targeted_adoption_commit(
        State(state.clone()),
        auth,
        Path((list_id, plan_id)),
        Json(request),
    )
    .await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_extraction_and_sql_share_one_precedence() {
        let metadata = json!({
            "image": {"medium_url": "https://example.test/image.jpg"},
            "primary_image": "https://example.test/primary.jpg",
            "raw_provider_payload": {"image": {"original_url": "https://example.test/raw.jpg"}},
            "cover_image_url": "https://example.test/cover.jpg"
        });
        assert_eq!(
            cover_from_metadata(&metadata),
            Some("https://example.test/primary.jpg")
        );
        let without_direct = json!({"image": {"small_url": " https://example.test/small.jpg "}});
        assert_eq!(
            cover_from_metadata(&without_direct),
            Some("https://example.test/small.jpg")
        );
        let raw_only = json!({"raw_provider_payload": {"primary_image": "https://example.test/raw-primary.jpg"}});
        assert_eq!(
            cover_from_metadata(&raw_only),
            Some("https://example.test/raw-primary.jpg")
        );
        assert_eq!(cover_from_metadata(&json!({})), None);
        let sql = cover_sql("x.metadata_json");
        assert!(sql.starts_with("COALESCE("));
        for expected in [
            "x.metadata_json->>'primary_image'",
            "x.metadata_json#>>'{image,original_url}'",
            "x.metadata_json#>>'{raw_provider_payload,image,icon_url}'",
            "x.metadata_json#>>'{raw_provider_payload,primary_image}'",
            "x.metadata_json->>'cover_image_url'",
        ] {
            assert!(sql.contains(expected), "missing {expected} in {sql}");
        }
        assert!(!sql.contains("$1"), "cover SQL must not consume bind slots");
    }

    #[test]
    fn provider_patch_omits_null_cover_and_keeps_first_nonempty_size() {
        let payload = json!({"id": 42, "image": {"original_url": "", "super_url": " https://example.test/super.jpg "}});
        assert_eq!(
            cover_patch_from_provider_row(&payload),
            Some(json!({"primary_image": "https://example.test/super.jpg"}))
        );
        assert_eq!(
            cover_patch_from_provider_row(&json!({"id": 42, "image": null})),
            None
        );
        assert_eq!(
            cover_patch_from_provider_row(&json!({"id": 42, "image": {"original_url": "  "}})),
            None
        );
    }

    #[test]
    fn cover_id_batches_are_bounded_and_deduplicated() {
        let ids: Vec<String> = (1..=205)
            .map(|n| n.to_string())
            .chain(
                [" 42 ", "bad", "", "999999999999999999999999"]
                    .iter()
                    .map(|s| s.to_string()),
            )
            .collect();
        let chunks = cover_id_chunks(&ids);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), 100);
        assert_eq!(chunks[0][0], "1");
        assert!(chunks
            .iter()
            .flatten()
            .all(|id| id.bytes().all(|b| b.is_ascii_digit())));
        assert_eq!(cover_id_chunks(&[]).len(), 0);
    }

    #[test]
    fn adopted_ids_are_read_from_the_durable_selection() {
        let selections = json!({"adopted_issue_ids": [7, 7, 9, -1, "bad", 11]});
        assert_eq!(adopted_issue_ids(Some(&selections)), vec![7, 9, 11]);
        assert_eq!(adopted_issue_ids(None), Vec::<i32>::new());
        assert_eq!(adopted_issue_ids(Some(&json!({}))), Vec::<i32>::new());
    }

    #[tokio::test]
    async fn batched_cover_fetch_uses_one_bounded_request_per_chunk() {
        let previous = std::env::var("COMICVINE_API_KEY").ok();
        std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
        let fake = Arc::new(crate::outbound::RecordingFakeOutbound::new());
        let body = json!({
            "status_code": 1,
            "results": [
                {"id": 7, "image": {"original_url": "https://example.test/7.jpg"}},
                {"id": 9, "image": {}}
            ]
        });
        fake.push_ok(
            axum::http::StatusCode::OK,
            axum::http::HeaderMap::new(),
            bytes::Bytes::from(body.to_string()),
        );
        let outbound: Arc<dyn OutboundHttp> = fake.clone();
        let patches = fetch_cover_patches(
            &ComicVineLimits::default(),
            &outbound,
            &["7".to_owned(), "9".to_owned(), "7".to_owned()],
        )
        .await;
        assert_eq!(
            patches,
            vec![(
                "7".to_owned(),
                json!({"primary_image": "https://example.test/7.jpg"})
            )]
        );
        let calls = fake.calls();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].path.contains("filter=id:7|9"));
        assert!(calls[0].path.contains("field_list=id,image"));
        match previous {
            Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
            None => std::env::remove_var("COMICVINE_API_KEY"),
        }
    }
}
