//! Cached read-through for ComicVine series imports (#6201).
//!
//! The global ComicVine authority owns the canonical series identity and its
//! provider metadata. A reader importing a series another reader already
//! imported must reuse that identity and metadata without a provider lookup,
//! while a reader retrying their own import still refreshes the roster.

use crate::{comicvine_global_mappings as global_mappings, db, ApiError, AppState};
use serde_json::Value;
use std::sync::Arc;

/// Resolve a series from the shared authority before any provider request.
///
/// Returns the cached provider volume payload and the cached roster rows when
/// all of them are available. `None` deliberately falls back to the provider:
/// the caller already imported this series (so a retry can adopt new issues),
/// or the cache is incomplete.
pub(crate) async fn cached_series_import(
    state: &Arc<AppState>,
    user_id: i32,
    volume_id: i32,
) -> Result<Option<(Value, Vec<Value>)>, ApiError> {
    let mut connection = db::checkout(state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    let external_id = volume_id.to_string();
    // A reader who already imported the series is retrying it, and a retry is
    // the only way to adopt newly published roster entries; leave that path on
    // the provider. The cached global path is for a reader importing it first.
    let already_imported = tx
        .query_opt(
            "SELECT t.id FROM thread_external_series_mappings m \
             JOIN threads t ON t.id = m.thread_id \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE t.user_id = $1 AND m.status = 'confirmed' \
               AND e.entity_type = 'series' AND e.provider = 'comicvine' \
               AND e.external_id = $2 LIMIT 1",
            &[&user_id, &external_id],
        )
        .await
        .map_err(db::query_error)?;
    if already_imported.is_some() {
        return Ok(None);
    }
    let Some(mapping) =
        global_mappings::resolve_by_identity(&tx, global_mappings::Scope::Series, &external_id)
            .await?
    else {
        return Ok(None);
    };
    let volume_metadata = tx
        .query_opt(
            "SELECT metadata_json FROM external_identities \
             WHERE id = $1 AND provider = 'comicvine' AND entity_type = 'series' \
               AND json_typeof(metadata_json -> 'raw_provider_payload') = 'object'",
            &[&mapping.external_identity_id],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| row.get::<_, Value>(0));
    let Some(volume_data) = volume_metadata
        .as_ref()
        .and_then(|metadata| metadata.get("raw_provider_payload"))
        .filter(|value| value.is_object())
    else {
        return Ok(None);
    };
    let rows: Vec<Value> = tx
        .query(
            "SELECT metadata_json -> 'raw_provider_payload' \
             FROM external_identities \
             WHERE provider = 'comicvine' AND entity_type = 'issue' \
               AND metadata_json -> 'volume' ->> 'id' = $1 \
               AND json_typeof(metadata_json -> 'raw_provider_payload') = 'object' \
             ORDER BY id",
            &[&external_id],
        )
        .await
        .map_err(db::query_error)?
        .iter()
        .filter_map(|row| row.get::<_, Option<Value>>(0))
        .collect();
    tx.commit().await.map_err(db::query_error)?;
    if rows.is_empty() {
        return Ok(None);
    }
    Ok(Some((volume_data.clone(), rows)))
}
