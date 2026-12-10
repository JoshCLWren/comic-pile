//! Type definitions for the reconciliation report.

use crate::global_cbl::api::GlobalCblUnresolvedReference;
use serde_json::Value;

/// One ordered canonical comic reference inside a shared definition.
#[derive(Debug, Clone, serde::Serialize)]
pub struct IdentitySequenceEntry {
    pub position: i32,
    pub identity_key: String,
    pub external_issue_identity_id: Option<i32>,
    pub issue_id: Option<i32>,
    pub is_checkpoint: bool,
    pub checkpoint_target_issue_ids: Vec<i32>,
    pub gate: String,
}

/// Durable evidence for a definition conflict.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DefinitionConflict {
    pub id: i32,
    pub definition_id: i32,
    pub losing_custom_cbl_list_id: i32,
    pub winning_custom_cbl_list_id: i32,
    pub reason: String,
    pub created_at: String,
}

/// Personal state for one issue identity at a point in time.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PersonalStateEntry {
    pub identity_key: String,
    pub external_issue_identity_id: Option<i32>,
    pub mapped_issue_id: Option<i32>,
    pub read_marker: Value,
    pub rating: Option<f64>,
    pub queue: Value,
    pub dependencies: Value,
    pub exclusion: Value,
    pub effective_eligibility: String,
}

/// Delta between snapshot and live personal state for one identity.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PersonalStateDelta {
    pub identity_key: String,
    pub changed: bool,
    pub snapshot: Option<PersonalStateEntry>,
    pub live: Option<PersonalStateEntry>,
}

/// Aggregated personal-state report for the caller.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PersonalStateReport {
    pub has_snapshot: bool,
    pub snapshot_id: Option<i32>,
    pub captured_at: Option<String>,
    pub difference_count: i32,
    pub deltas: Vec<PersonalStateDelta>,
}

/// Full reconciliation report for a shared definition.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DefinitionReconciliationReport {
    pub definition_id: i32,
    pub definition_key: String,
    pub name: String,
    pub mode: String,
    pub authority_user_id: i32,
    pub authority_custom_cbl_list_id: Option<i32>,
    pub source_cbl_source_list_id: Option<i32>,
    pub source_revision_sha: Option<String>,
    pub source_content_hash: Option<String>,
    pub migrated_ordered_identity_sequence: Vec<IdentitySequenceEntry>,
    pub live_ordered_identity_sequence: Vec<IdentitySequenceEntry>,
    pub identity_sequence_changed: bool,
    pub conflicts: Vec<DefinitionConflict>,
    pub adoption_count: i32,
    pub unresolved_definition_entries: Vec<super::api::GlobalCblUnresolvedReference>,
    pub unresolved_adopter_entries: Vec<super::api::GlobalCblUnresolvedReference>,
    pub personal_state: PersonalStateReport,
}

#[derive(Debug)]
pub(crate) struct SnapshotRow {
    pub id: i32,
    pub captured_at: String,
    pub _definition_identity_sequence: Value,
    pub personal_state_json: Value,
}
