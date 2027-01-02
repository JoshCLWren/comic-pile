//! Collection-exclusion snapshot used by release sync's per-source guard.

use crate::{db, ApiError};
use serde_json::Value;

/// The stored ComicVine issue, its merge state, and the stored metadata.
pub(super) async fn stored_issue_identity(
    tx: &tokio_postgres::Transaction<'_>,
    external_id: &str,
    external_url: Option<&str>,
    metadata: &Value,
) -> Result<Option<(i32, bool, Value)>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT id, \
                    old || $3::jsonb = old AND ($2::text IS NULL OR external_url IS NOT DISTINCT FROM $2), \
                    old \
             FROM (SELECT id, external_url, COALESCE(metadata_json::jsonb, '{}'::jsonb) AS old \
                   FROM external_identities \
                   WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = $1 \
                   FOR UPDATE) stored",
            &[&external_id, &external_url, &metadata],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| (row.get(0), row.get(1), row.get(2))))
}

/// ComicVine volume evidence an issue identity carries, matching the keys the
/// blocked snapshot reads (`volume_id`, `volume.id`).
fn volume_evidence_from_metadata(metadata: &Value) -> Option<String> {
    fn text(value: &Value) -> Option<String> {
        match value {
            Value::String(raw) => {
                let trimmed = raw.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            }
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        }
    }
    metadata
        .get("volume_id")
        .and_then(text)
        .or_else(|| metadata.get("volume").and_then(|volume| volume.get("id")).and_then(text))
}

/// The issue identity's volume evidence after the merge the upsert performs:
/// stored keys the roster omits survive the `||` merge.
pub(super) fn volume_evidence_after_merge(
    stored: Option<&Value>,
    patch: &Value,
) -> Option<String> {
    match stored {
        Some(old) => {
            let mut merged = old.clone();
            if let (Some(base), Some(patch)) = (merged.as_object_mut(), patch.as_object()) {
                for (key, value) in patch {
                    base.insert(key.clone(), value.clone());
                }
            }
            volume_evidence_from_metadata(&merged)
        }
        None => volume_evidence_from_metadata(patch),
    }
}

#[derive(Debug, Default)]
pub(super) struct Exclusions {
    volume_ids: std::collections::HashSet<i32>,
    thread_ids: std::collections::HashSet<i32>,
    issue_ids: std::collections::HashSet<i32>,
}

impl Exclusions {
    pub(super) fn excludes_source(&self, thread_id: i32, volume_id: i32) -> bool {
        self.thread_ids.contains(&thread_id) || self.volume_ids.contains(&volume_id)
    }

    pub(super) fn excludes_issue(&self, issue_id: i32, thread_id: i32) -> bool {
        self.issue_ids.contains(&issue_id) || self.thread_ids.contains(&thread_id)
    }

    /// Whether an identity carrying this volume evidence is excluded.
    /// Normalization matches the blocked snapshot's volume evidence.
    pub(super) fn excludes_volume(&self, provider: &str, volume: &str) -> bool {
        let (provider, volume) = crate::option_inputs::normalize_volume(provider, volume);
        if provider != "comicvine" {
            return false;
        }
        match volume.parse::<i32>() {
            Ok(id) => self.volume_ids.contains(&id),
            Err(_) => false,
        }
    }
}

pub(super) async fn load_release_exclusions(
    connection: &impl deadpool_postgres::GenericClient,
    user_id: i32,
) -> Result<Exclusions, ApiError> {
    let rows = connection
        .query(
            "SELECT provider, external_volume_id, thread_id, issue_id \
             FROM collection_exclusions WHERE user_id = $1 ORDER BY id",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut out = Exclusions::default();
    for row in &rows {
        let provider: Option<String> = row.get(0);
        let external_volume_id: Option<String> = row.get(1);
        let thread_id: Option<i32> = row.get(2);
        let issue_id: Option<i32> = row.get(3);
        if let Some(tid) = thread_id {
            out.thread_ids.insert(tid);
        }
        if let Some(iid) = issue_id {
            out.issue_ids.insert(iid);
        }
        if provider.as_deref() == Some("comicvine") {
            if let Some(vol) = external_volume_id {
                let text = vol.trim().strip_prefix("4050-").unwrap_or(vol.trim());
                if !text.chars().all(|c| c.is_ascii_digit()) || text.is_empty() {
                    return Err(ApiError::Internal(
                        "Collection exclusion has an invalid ComicVine volume identity".to_string(),
                    ));
                }
                if let Ok(id) = text.parse::<i32>() {
                    out.volume_ids.insert(id);
                }
            }
        }
    }
    Ok(out)
}
