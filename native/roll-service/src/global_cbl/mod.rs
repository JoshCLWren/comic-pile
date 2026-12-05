//! Global canonical CBL definitions and personal reader adoptions (#6202).
//!
//! A definition is authored once and shared. Adoption is a personal record:
//! adopting or removing an adoption never writes read state, ratings, queue
//! rows or another reader's graph. Definition edits require trusted authorship
//! and a matching revision, and are validated for cycle-free authored order.
//!
//! The live Reading List execution path (`reading_list.rs`, `custom_cbl.rs`)
//! remains the sole execution model. An adoption materializes a *personal
//! participation list* in `custom_cbl_lists` whose entries are mapped to the
//! reader's own issues; the authored order/mode/checkpoints/gates stay in the
//! single shared definition. That keeps read history, ratings and queue state
//! on the reader's own issues while removing per-user duplicate definitions.

pub mod api;
pub mod domain;
pub(crate) mod participation;

use crate::{db, ApiError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use utoipa::ToSchema;

pub(crate) const QUEUE_LOCK_NAMESPACE: i32 = 699001;
const MAX_ENTRIES: usize = 10_000;

#[derive(Debug, Serialize, ToSchema)]
pub struct GlobalCblEntry {
    pub position: i32,
    pub identity_key: String,
    pub canonical_identity_id: Option<i32>,
    pub legacy_issue_id: Option<i32>,
    pub series_name: String,
    pub issue_number: String,
    pub is_checkpoint: bool,
    pub checkpoint_targets: Vec<String>,
    pub gate: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GlobalCblDefinition {
    pub definition_key: String,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub revision: i32,
    pub source_list_id: Option<i32>,
    pub author_user_id: i32,
    pub adopted: bool,
    pub entries: Vec<GlobalCblEntry>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GlobalCblSummary {
    pub definition_key: String,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub revision: i32,
    pub source_list_id: Option<i32>,
    pub adopted: bool,
    pub issue_count: i32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GlobalCblReconciliation {
    pub definition_key: String,
    pub global_sequence: String,
    /// Immutable authored sequence captured at migration time.
    pub migration_sequence: String,
    pub sequence_changed: bool,
    pub conflict_count: i32,
    pub revision: i32,
    /// Authored entries that no adopter can yet resolve to an owned issue.
    pub unresolved_adopter_entries: i32,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct GlobalCblEntryWrite {
    pub position: i32,
    pub identity_key: String,
    #[serde(default)]
    pub is_checkpoint: bool,
    #[serde(default)]
    pub checkpoint_targets: Vec<String>,
    #[serde(default = "default_gate")]
    pub gate: String,
}

fn default_gate() -> String {
    "none".to_string()
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GlobalCblDefinitionEdit {
    pub expected_revision: i32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub entries: Option<Vec<GlobalCblEntryWrite>>,
}

type DefinitionRow = (
    i64,
    String,
    String,
    Option<String>,
    String,
    i32,
    Option<i32>,
    i32,
    bool,
);

pub(crate) async fn lock_reader(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "SELECT pg_advisory_xact_lock($1,$2)",
        &[&QUEUE_LOCK_NAMESPACE, &user_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

pub(crate) async fn definition_row(
    conn: &impl deadpool_postgres::GenericClient,
    definition_key: &str,
    user_id: i32,
) -> Result<Option<DefinitionRow>, ApiError> {
    let row = conn
        .query_opt(
            "SELECT g.id, g.definition_key, g.name, g.description, g.mode, g.revision,
                    g.source_list_id, g.author_user_id,
                    EXISTS(SELECT 1 FROM global_cbl_adoptions a
                           WHERE a.global_list_id=g.id AND a.user_id=$2)
             FROM global_cbl_lists g WHERE g.definition_key=$1",
            &[&definition_key, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| {
        (
            row.get(0),
            row.get(1),
            row.get(2),
            row.get(3),
            row.get(4),
            row.get(5),
            row.get(6),
            row.get(7),
            row.get(8),
        )
    }))
}

pub(crate) async fn entries_for(
    conn: &impl deadpool_postgres::GenericClient,
    global_list_id: i64,
) -> Result<Vec<GlobalCblEntry>, ApiError> {
    let rows = conn
        .query(
            "SELECT position, identity_key, canonical_identity_id, legacy_issue_id,
                    series_name, issue_number, is_checkpoint, checkpoint_target_keys, gate
             FROM global_cbl_entries WHERE global_list_id=$1 ORDER BY position, id",
            &[&global_list_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| {
            let targets: serde_json::Value = row.get(7);
            GlobalCblEntry {
                position: row.get(0),
                identity_key: row.get(1),
                canonical_identity_id: row.get(2),
                legacy_issue_id: row.get(3),
                series_name: row.get(4),
                issue_number: row.get(5),
                is_checkpoint: row.get(6),
                checkpoint_targets: targets
                    .as_array()
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                gate: row.get(8),
            }
        })
        .collect())
}

pub(crate) fn definition_from(
    row: DefinitionRow,
    entries: Vec<GlobalCblEntry>,
) -> GlobalCblDefinition {
    GlobalCblDefinition {
        definition_key: row.1,
        name: row.2,
        description: row.3,
        mode: row.4,
        revision: row.5,
        source_list_id: row.6,
        author_user_id: row.7,
        adopted: row.8,
        entries,
    }
}

/// Validate an authored sequence before it is stored globally.
///
/// Positions must be 1..n, identity keys are bounded and typed, gates are
/// constrained, and a checkpoint may only target an earlier entry. This makes
/// shared edits cycle-safe for every reader that has adopted the definition.
pub(crate) fn validate_entries(
    entries: &[GlobalCblEntryWrite],
) -> Result<Vec<GlobalCblEntryWrite>, ApiError> {
    if entries.is_empty() || entries.len() > MAX_ENTRIES {
        return Err(ApiError::BadRequest(format!(
            "entries must contain between 1 and {MAX_ENTRIES} items"
        )));
    }
    let mut ordered = entries.to_vec();
    ordered.sort_by_key(|entry| entry.position);
    let mut positions = BTreeMap::new();
    for (index, entry) in ordered.iter().enumerate() {
        if entry.position != index as i32 + 1 {
            return Err(ApiError::BadRequest("positions must be 1..n".to_string()));
        }
        if entry.identity_key.len() > 255
            || !matches!(
                entry.identity_key.split(':').next(),
                Some("ext" | "issue" | "catalog")
            )
            || entry
                .identity_key
                .rsplit(':')
                .next()
                .and_then(|value| value.parse::<i32>().ok())
                .is_none_or(|value| value <= 0)
        {
            return Err(ApiError::BadRequest(format!(
                "Invalid identity_key: {}",
                entry.identity_key
            )));
        }
        if !matches!(entry.gate.as_str(), "none" | "hold" | "after_previous") {
            return Err(ApiError::BadRequest("Invalid gate".to_string()));
        }
        if entry.checkpoint_targets.len() > MAX_ENTRIES {
            return Err(ApiError::BadRequest(
                "Too many checkpoint targets".to_string(),
            ));
        }
        for target in &entry.checkpoint_targets {
            let target_position = positions.get(target).copied().ok_or_else(|| {
                ApiError::BadRequest(format!(
                    "Checkpoint target {target} must be an earlier entry"
                ))
            })?;
            if target_position >= entry.position {
                return Err(ApiError::BadRequest(format!(
                    "Checkpoint target {target} must be an earlier entry"
                )));
            }
        }
        if entry.is_checkpoint {
            positions.insert(entry.identity_key.clone(), entry.position);
        }
    }
    Ok(ordered)
}

/// Edit a global definition. Only the trusted author (or an administrator) may
/// write, and `expected_revision` fences concurrent edits.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_targets_must_be_earlier_and_self_cycle_rejected() {
        let entries = vec![
            GlobalCblEntryWrite {
                position: 1,
                identity_key: "ext:10".to_string(),
                is_checkpoint: true,
                checkpoint_targets: vec![],
                gate: "none".to_string(),
            },
            GlobalCblEntryWrite {
                position: 2,
                identity_key: "ext:11".to_string(),
                is_checkpoint: false,
                checkpoint_targets: vec!["ext:10".to_string()],
                gate: "after_previous".to_string(),
            },
        ];
        assert!(validate_entries(&entries).is_ok());
        let mut cyclic = entries;
        cyclic[0].checkpoint_targets = vec!["ext:11".to_string()];
        assert!(validate_entries(&cyclic).is_err());
    }

    #[test]
    fn invalid_identity_and_gate_are_rejected() {
        let entry = GlobalCblEntryWrite {
            position: 1,
            identity_key: "ext:0".to_string(),
            is_checkpoint: false,
            checkpoint_targets: vec![],
            gate: "none".to_string(),
        };
        assert!(validate_entries(&[entry]).is_err());
        let entry = GlobalCblEntryWrite {
            position: 1,
            identity_key: "issue:7".to_string(),
            is_checkpoint: false,
            checkpoint_targets: vec![],
            gate: "bogus".to_string(),
        };
        assert!(validate_entries(&[entry]).is_err());
    }
}
