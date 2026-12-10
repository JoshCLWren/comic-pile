//! Reconciliation report for shared CBL definitions and personal state (#6293).
//!
//! Compares the migrated/rollout baseline with live definition and the caller's
//! live personal state. Personal-state deltas are computed only for the
//! authenticated caller and never expose another reader's state.

pub mod diff;
pub mod loaders;
pub mod types;

// Re-export public types at the top so they're available throughout the module
pub use types::{
    DefinitionConflict, DefinitionReconciliationReport, IdentitySequenceEntry,
    PersonalStateDelta, PersonalStateEntry, PersonalStateReport,
};

use crate::{db, ApiError, AppState};
use crate::global_cbl::domain;
use std::sync::Arc;

/// Load the full reconciliation report for a definition and authenticated user.
pub(crate) async fn load_reconciliation_report(
    state: &Arc<AppState>,
    user_id: i32,
    definition_id: i32,
) -> Result<DefinitionReconciliationReport, ApiError> {
    let detail = domain::load_detail(state, user_id, definition_id).await?;
    let conn = db::checkout(state).await?;
    let conflicts = loaders::load_conflicts(&conn, definition_id).await?;
    let migrated = loaders::load_migrated_sequence(
        &conn,
        &detail.summary.definition_key,
        detail.summary.authority_custom_cbl_list_id,
    )
    .await?;
    let live = loaders::sequence_from_definition(&detail);
    let migrated_keys: Vec<String> = migrated.iter().map(|e| e.identity_key.clone()).collect();
    let live_keys: Vec<String> = live.iter().map(|e| e.identity_key.clone()).collect();
    let identity_sequence_changed = migrated_keys != live_keys;

    let snapshot = loaders::load_personal_snapshot(&conn, definition_id, user_id).await?;
    let live_personal = loaders::load_live_personal_state(&conn, definition_id, user_id).await?;
    let (has_snapshot, snapshot_id, captured_at, snap_entries) = match snapshot {
        Some(s) => {
            let entries = diff::parse_personal_state_json(s.personal_state_json.clone());
            (true, Some(s.id), Some(s.captured_at.clone()), entries)
        }
        None => (false, None, None, Vec::new()),
    };
    let deltas = if has_snapshot {
        diff::diff_personal_state(&snap_entries, &live_personal)
    } else {
        // No snapshot: report live state with no baseline differences.
        live_personal
            .iter()
            .map(|e| crate::global_cbl::reconciliation::types::PersonalStateDelta {
                identity_key: e.identity_key.clone(),
                changed: false,
                snapshot: None,
                live: Some(e.clone()),
            })
            .collect()
    };
    let difference_count = deltas.iter().filter(|d| d.changed).count() as i32;

    Ok(DefinitionReconciliationReport {
        definition_id: detail.summary.id,
        definition_key: detail.summary.definition_key.clone(),
        name: detail.summary.name.clone(),
        mode: detail.summary.mode.clone(),
        authority_user_id: detail.summary.authority_user_id,
        authority_custom_cbl_list_id: detail.summary.authority_custom_cbl_list_id,
        source_cbl_source_list_id: detail.summary.source_cbl_source_list_id,
        source_revision_sha: detail.summary.source_revision_sha.clone(),
        source_content_hash: detail.summary.source_content_hash.clone(),
        migrated_ordered_identity_sequence: migrated,
        live_ordered_identity_sequence: live,
        identity_sequence_changed,
        conflicts,
        adoption_count: detail.summary.adopter_count,
        unresolved_definition_entries: detail
            .unresolved_references
            .iter()
            .map(loaders::unresolved_dto)
            .collect(),
        unresolved_adopter_entries: detail
            .my_unresolved_references
            .iter()
            .map(loaders::unresolved_dto)
            .collect(),
        personal_state: crate::global_cbl::reconciliation::types::PersonalStateReport {
            has_snapshot,
            snapshot_id,
            captured_at,
            difference_count,
            deltas,
        },
    })
}

// Re-export public types
pub use types::{
    DefinitionConflict, DefinitionReconciliationReport, IdentitySequenceEntry,
    PersonalStateDelta, PersonalStateEntry, PersonalStateReport,
};
