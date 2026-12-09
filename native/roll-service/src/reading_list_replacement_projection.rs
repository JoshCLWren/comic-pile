//! Source-adoption projection reused by Reading List replacement preview/commit.

use crate::{issue_identity::adoption_preview_for, ApiError, AppState};
use serde_json::Value as JsonValue;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// One canonical evaluator pass. Reuse of `adoption_preview_for` keeps source
/// identity, resolution, checkbox selection and collection exclusions in the
/// adoption engine; this service only projects the result onto an owned list.
pub(crate) struct AdoptionProjection {
    pub(crate) source_list_id: i32,
    pub(crate) content_hash: String,
    pub(crate) revision_sha: String,
    pub(crate) adopted_ids: Vec<i32>,
    pub(crate) unresolved_count: i32,
    pub(crate) series_names: HashMap<i32, (String, String)>,
    pub(crate) adoption_entries: Vec<JsonValue>,
}

pub(crate) async fn adoption_projection(
    state: &Arc<AppState>,
    user_id: i32,
    source_list_id: i32,
    series_decisions: &HashMap<String, bool>,
    entry_decisions: &HashMap<String, bool>,
) -> Result<AdoptionProjection, ApiError> {
    let preview = adoption_preview_for(
        state,
        user_id,
        source_list_id,
        series_decisions,
        entry_decisions,
    )
    .await
    .map_err(crate::reading_list_replacement::identity_error)?;
    let mut adopted_ids = Vec::new();
    let mut seen = HashSet::new();
    let mut unresolved_count = 0;
    let mut series_names = HashMap::new();
    let mut adoption_entries = Vec::with_capacity(preview.entries.len());
    for entry in preview.entries {
        if let Some(issue_id) = entry.resolved_issue_id {
            series_names
                .entry(issue_id)
                .or_insert_with(|| (entry.series_name.clone(), entry.issue_number.clone()));
        }
        if entry.adopted {
            if let Some(issue_id) = entry.resolved_issue_id {
                if seen.insert(issue_id) {
                    adopted_ids.push(issue_id);
                }
            } else {
                unresolved_count += 1;
            }
        } else {
            unresolved_count += 1;
        }
        adoption_entries.push(serde_json::to_value(&entry).unwrap_or(JsonValue::Null));
    }
    Ok(AdoptionProjection {
        source_list_id: preview.source.source_list_id,
        content_hash: preview.source.content_hash,
        revision_sha: preview.source.revision_sha,
        adopted_ids,
        unresolved_count,
        series_names,
        adoption_entries,
    })
}
