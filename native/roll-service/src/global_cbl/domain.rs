//! Shared-definition reads and trusted authored edits for global CBLs (#6288).
//!
//! Handlers stay thin (see `api`); definition rules, revision fencing, and
//! propagation transactions live here. SQL is confined to this module and the
//! `participation` projection builder, and every multi-row read or write is a
//! single set-based statement — never per-row queries in a loop over entries.

use crate::{
    auth::AuthenticatedUser,
    db,
    global_cbl::participation,
    reading_list::{validate_mode, validate_name, QUEUE_LOCK_NAMESPACE},
    ApiError, AppState,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;
use tokio_postgres::{Row, Transaction};

/// Authored fields owned by the shared definition (see module docs).
pub(crate) const AUTHORED_FIELDS: &[&str] = &[
    "name",
    "description",
    "mode",
    "entries.position",
    "entries.external_issue_identity_id",
    "entries.issue_id",
    "entries.is_checkpoint",
    "entries.checkpoint_target_issue_ids",
    "entries.gate",
    "source_links",
];

/// Personal fields owned by each reader's participation (see module docs).
pub(crate) const PERSONAL_FIELDS: &[&str] = &[
    "entries.skipped",
    "overlap_decisions",
    "read_state",
    "ratings",
    "queue_position",
    "exclusions",
    "personal_progress",
];

/// Bound on authored entries accepted in one definition edit.
pub(crate) const MAX_DEFINITION_ENTRIES: usize = 10_000;
/// Bound on checkpoint targets per authored entry.
pub(crate) const MAX_CHECKPOINT_TARGETS: usize = 10_000;
const EDITABLE_GATES: [&str; 3] = ["none", "hold", "after_previous"];

/// One ordered canonical comic reference inside a shared definition.
#[derive(Debug, Clone)]
pub(crate) struct DefinitionEntryRecord {
    pub id: i32,
    pub position: i32,
    pub issue_id: Option<i32>,
    pub external_issue_identity_id: Option<i32>,
    pub is_checkpoint: bool,
    pub checkpoint_target_issue_ids: Vec<i32>,
    pub gate: String,
}

/// Durable evidence for a comic reference that cannot be resolved yet.
#[derive(Debug, Clone)]
pub(crate) struct UnresolvedReferenceRecord {
    pub id: i32,
    pub definition_id: i32,
    pub custom_cbl_list_id: Option<i32>,
    pub position: i32,
    pub external_issue_identity_id: Option<i32>,
    pub external_series_identity_id: Option<i32>,
    pub series_name: Option<String>,
    pub issue_number: Option<String>,
    pub volume_year: Option<i32>,
    pub publication_year: Option<i32>,
    pub evidence_json: Value,
}

/// A shared definition plus the caller's adoption state.
#[derive(Debug, Clone)]
pub(crate) struct DefinitionSummaryRecord {
    pub id: i32,
    pub definition_key: String,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub authority_user_id: i32,
    pub authority_custom_cbl_list_id: Option<i32>,
    pub source_cbl_source_list_id: Option<i32>,
    pub source_revision_sha: Option<String>,
    pub source_content_hash: Option<String>,
    /// Optimistic-concurrency token: the definition's `updated_at` text.
    /// Echo it as `expected_revision` on edit; a mismatch is a stale read.
    pub revision: String,
    pub created_at: String,
    pub updated_at: String,
    pub entry_count: i32,
    pub adopter_count: i32,
    pub my_adoption_id: Option<i32>,
    pub my_custom_cbl_list_id: Option<i32>,
    pub my_resolved_entry_count: i32,
    pub my_unresolved_reference_count: i32,
}

/// Full detail read: summary, authored entries, shared unresolved evidence,
/// and the caller's own pending references.
#[derive(Debug, Clone)]
pub(crate) struct DefinitionDetailRecord {
    pub summary: DefinitionSummaryRecord,
    pub entries: Vec<DefinitionEntryRecord>,
    pub unresolved_references: Vec<UnresolvedReferenceRecord>,
    pub my_unresolved_references: Vec<UnresolvedReferenceRecord>,
}

/// Frozen definition snapshot used to (re)build participation projections.
#[derive(Debug, Clone)]
pub(crate) struct DefinitionSnapshot {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub authority_user_id: i32,
    pub source_cbl_source_list_id: Option<i32>,
    pub entries: Vec<DefinitionEntryRecord>,
}

/// One authored entry supplied by a trusted definition edit.
#[derive(Debug, Clone)]
pub(crate) struct AuthoredEntryWrite {
    pub external_issue_identity_id: Option<i32>,
    pub issue_id: Option<i32>,
    pub is_checkpoint: bool,
    pub checkpoint_target_issue_ids: Vec<i32>,
    pub gate: String,
}

/// Outcome of a successful trusted edit.
#[derive(Debug, Clone)]
pub(crate) struct EditOutcome {
    pub revision: String,
    pub propagated_adoption_count: i32,
}

const SUMMARY_SELECT: &str = r#"
SELECT d.id, d.definition_key, d.name, d.description, d.mode,
       d.authority_user_id, d.authority_custom_cbl_list_id,
       d.source_cbl_source_list_id, d.source_revision_sha, d.source_content_hash,
       d.updated_at::text, d.created_at::text,
       (SELECT count(*)::int FROM global_cbl_definition_entries e WHERE e.definition_id = d.id),
       (SELECT count(*)::int FROM global_cbl_definition_adoptions a WHERE a.definition_id = d.id),
       my.id, my.custom_cbl_list_id,
       (SELECT count(*)::int FROM custom_cbl_entries ce WHERE ce.list_id = my.custom_cbl_list_id),
       (SELECT count(*)::int FROM global_cbl_definition_unresolved_references ur
         WHERE ur.custom_cbl_list_id = my.custom_cbl_list_id
           AND ur.evidence_json->>'scope' = 'adopter_participation')
FROM global_cbl_definitions d
LEFT JOIN global_cbl_definition_adoptions my
       ON my.definition_id = d.id AND my.user_id = $1
"#;

fn summary_from_row(row: &Row) -> DefinitionSummaryRecord {
    let updated_at: String = row.get(10);
    DefinitionSummaryRecord {
        id: row.get(0),
        definition_key: row.get(1),
        name: row.get(2),
        description: row.get(3),
        mode: row.get(4),
        authority_user_id: row.get(5),
        authority_custom_cbl_list_id: row.get(6),
        source_cbl_source_list_id: row.get(7),
        source_revision_sha: row.get(8),
        source_content_hash: row.get(9),
        revision: updated_at.clone(),
        created_at: row.get(11),
        updated_at,
        entry_count: row.get(12),
        adopter_count: row.get(13),
        my_adoption_id: row.get(14),
        my_custom_cbl_list_id: row.get(15),
        my_resolved_entry_count: row.get::<_, Option<i32>>(16).unwrap_or(0),
        my_unresolved_reference_count: row.get::<_, Option<i32>>(17).unwrap_or(0),
    }
}

fn unresolved_from_row(row: &Row) -> UnresolvedReferenceRecord {
    UnresolvedReferenceRecord {
        id: row.get(0),
        definition_id: row.get(1),
        custom_cbl_list_id: row.get(2),
        position: row.get(3),
        external_issue_identity_id: row.get(4),
        external_series_identity_id: row.get(5),
        series_name: row.get(6),
        issue_number: row.get(7),
        volume_year: row.get(8),
        publication_year: row.get(9),
        evidence_json: serde_json::from_str(&row.get::<_, String>(10)).unwrap_or(Value::Null),
    }
}

const UNRESOLVED_SELECT: &str = r#"
SELECT id, definition_id, custom_cbl_list_id, "position",
       external_issue_identity_id, external_series_identity_id,
       series_name, issue_number, volume_year, publication_year,
       evidence_json::text
FROM global_cbl_definition_unresolved_references
"#;

const ENTRY_SELECT: &str = r#"
SELECT id, "position", issue_id, external_issue_identity_id, is_checkpoint,
       checkpoint_target_issue_ids::text, gate
FROM global_cbl_definition_entries
WHERE definition_id = $1 ORDER BY "position", id
"#;

fn entries_from_rows(rows: &[Row]) -> Vec<DefinitionEntryRecord> {
    rows.iter()
        .map(|row| DefinitionEntryRecord {
            id: row.get(0),
            position: row.get(1),
            issue_id: row.get(2),
            external_issue_identity_id: row.get(3),
            is_checkpoint: row.get(4),
            checkpoint_target_issue_ids: serde_json::from_str::<Vec<i32>>(&row.get::<_, String>(5))
                .unwrap_or_default(),
            gate: row.get(6),
        })
        .collect()
}

fn not_found() -> ApiError {
    ApiError::NotFound("Global CBL definition not found".to_string())
}

/// List one bounded page of shared definitions with the caller's adoption
/// state folded in. Ordering is stable (name, then id) for token paging.
pub(crate) async fn load_summaries(
    state: &Arc<AppState>,
    user_id: i32,
    offset: i64,
    limit: i32,
) -> Result<Vec<DefinitionSummaryRecord>, ApiError> {
    let conn = db::checkout(state).await?;
    let rows = conn
        .query(
            &format!("{SUMMARY_SELECT} ORDER BY lower(d.name), d.id OFFSET $2 LIMIT $3"),
            &[&user_id, &offset, &limit],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows.iter().map(summary_from_row).collect())
}

/// Load one definition with entries and unresolved evidence for the caller.
pub(crate) async fn load_detail(
    state: &Arc<AppState>,
    user_id: i32,
    definition_id: i32,
) -> Result<DefinitionDetailRecord, ApiError> {
    let conn = db::checkout(state).await?;
    let summary_row = conn
        .query_opt(
            &format!("{SUMMARY_SELECT} WHERE d.id = $2"),
            &[&user_id, &definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let summary = summary_from_row(summary_row.as_ref().ok_or_else(not_found)?);
    let entry_rows = conn
        .query(ENTRY_SELECT, &[&definition_id])
        .await
        .map_err(db::query_error)?;
    let entries = entries_from_rows(&entry_rows);
    let shared_rows = conn
        .query(
            &format!(
                "{UNRESOLVED_SELECT} WHERE definition_id = $1 \
                 AND evidence_json->>'scope' IS DISTINCT FROM 'adopter_participation' \
                 ORDER BY \"position\", id"
            ),
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let unresolved_references = shared_rows.iter().map(unresolved_from_row).collect();
    let my_unresolved_references = match summary.my_custom_cbl_list_id {
        Some(list_id) => {
            let rows = conn
                .query(
                    &format!(
                        "{UNRESOLVED_SELECT} WHERE definition_id = $1 AND custom_cbl_list_id = $2 \
                         AND evidence_json->>'scope' = 'adopter_participation' \
                         ORDER BY \"position\", id"
                    ),
                    &[&definition_id, &list_id],
                )
                .await
                .map_err(db::query_error)?;
            rows.iter().map(unresolved_from_row).collect()
        }
        None => Vec::new(),
    };
    Ok(DefinitionDetailRecord {
        summary,
        entries,
        unresolved_references,
        my_unresolved_references,
    })
}

/// Validate authored entry writes before any mutation: bounded, gated
/// correctly, referencing a comic, and free of duplicate canonical refs.
pub(crate) fn validate_entry_writes(entries: &[AuthoredEntryWrite]) -> Result<(), ApiError> {
    if entries.is_empty() {
        return Err(ApiError::BadRequest(
            "entries must not be empty when supplied".to_string(),
        ));
    }
    if entries.len() > MAX_DEFINITION_ENTRIES {
        return Err(ApiError::BadRequest(format!(
            "entries must contain at most {MAX_DEFINITION_ENTRIES} items"
        )));
    }
    let mut seen_external: BTreeSet<i32> = BTreeSet::new();
    let mut seen_issues: BTreeSet<i32> = BTreeSet::new();
    for entry in entries {
        if entry.external_issue_identity_id.is_none() && entry.issue_id.is_none() {
            return Err(ApiError::BadRequest(
                "each entry must reference an external issue identity or an issue".to_string(),
            ));
        }
        if !EDITABLE_GATES.contains(&entry.gate.as_str()) {
            return Err(ApiError::BadRequest(format!(
                "entry gate must be one of {}",
                EDITABLE_GATES.join(", ")
            )));
        }
        if entry.checkpoint_target_issue_ids.len() > MAX_CHECKPOINT_TARGETS {
            return Err(ApiError::BadRequest(format!(
                "checkpoint_target_issue_ids must contain at most {MAX_CHECKPOINT_TARGETS} items"
            )));
        }
        if entry.checkpoint_target_issue_ids.iter().any(|t| *t <= 0) {
            return Err(ApiError::BadRequest(
                "checkpoint_target_issue_ids must be positive issue ids".to_string(),
            ));
        }
        if let Some(external) = entry.external_issue_identity_id {
            if external <= 0 || !seen_external.insert(external) {
                return Err(ApiError::BadRequest(
                    "external_issue_identity_id values must be positive and unique".to_string(),
                ));
            }
        }
        if let Some(issue_id) = entry.issue_id {
            if issue_id <= 0 || !seen_issues.insert(issue_id) {
                return Err(ApiError::BadRequest(
                    "issue_id values must be positive and unique".to_string(),
                ));
            }
        }
    }
    Ok(())
}

/// Snapshot read for the participation builder (no revision needed there).
pub(crate) async fn load_snapshot_for_participation(
    tx: &Transaction<'_>,
    definition_id: i32,
) -> Result<Option<DefinitionSnapshot>, ApiError> {
    Ok(load_snapshot(tx, definition_id, false)
        .await?
        .map(|(snapshot, _revision)| snapshot))
}

async fn load_snapshot(
    tx: &Transaction<'_>,
    definition_id: i32,
    for_update: bool,
) -> Result<Option<(DefinitionSnapshot, String)>, ApiError> {
    // The lock suffix is one of two literals chosen above, never caller text.
    let lock = if for_update { " FOR UPDATE" } else { "" };
    let row = tx
        .query_opt(
            &format!(
                "SELECT id, name, description, mode, authority_user_id, \
                        source_cbl_source_list_id, updated_at::text \
                 FROM global_cbl_definitions WHERE id = $1{lock}"
            ),
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let revision: String = row.get(6);
    let entry_rows = tx
        .query(ENTRY_SELECT, &[&definition_id])
        .await
        .map_err(db::query_error)?;
    Ok(Some((
        DefinitionSnapshot {
            id: row.get(0),
            name: row.get(1),
            description: row.get(2),
            mode: row.get(3),
            authority_user_id: row.get(4),
            source_cbl_source_list_id: row.get(5),
            entries: entries_from_rows(&entry_rows),
        },
        revision,
    )))
}

async fn lock_reader(tx: &Transaction<'_>, user_id: i32) -> Result<(), ApiError> {
    tx.execute(
        "SELECT pg_advisory_xact_lock($1,$2)",
        &[&QUEUE_LOCK_NAMESPACE, &user_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Entry references must exist; an `issue_id` reference must belong to the
/// editing authority (another reader's issue must never become a definition
/// reference). One set-based probe per reference kind.
async fn validate_entry_references(
    tx: &Transaction<'_>,
    editor_user_id: i32,
    entries: &[AuthoredEntryWrite],
) -> Result<(), ApiError> {
    let external_ids: Vec<i32> = entries
        .iter()
        .filter_map(|entry| entry.external_issue_identity_id)
        .collect();
    if !external_ids.is_empty() {
        let found = tx
            .query_one(
                "SELECT count(*)::int FROM external_identities WHERE id = ANY($1::int[])",
                &[&external_ids],
            )
            .await
            .map_err(db::query_error)?;
        let found: i32 = found.get(0);
        if found != external_ids.len() as i32 {
            return Err(ApiError::BadRequest(
                "entries reference an unknown external_issue_identity_id".to_string(),
            ));
        }
    }
    let issue_ids: Vec<i32> = entries.iter().filter_map(|entry| entry.issue_id).collect();
    if !issue_ids.is_empty() {
        let found = tx
            .query_one(
                "SELECT count(*)::int FROM issues i \
                 JOIN threads t ON t.id = i.thread_id AND t.user_id = $2 \
                 WHERE i.id = ANY($1::int[])",
                &[&issue_ids, &editor_user_id],
            )
            .await
            .map_err(db::query_error)?;
        let found: i32 = found.get(0);
        if found != issue_ids.len() as i32 {
            return Err(ApiError::BadRequest(
                "entries reference an issue that does not belong to the definition authority"
                    .to_string(),
            ));
        }
    }
    Ok(())
}

/// Replace the authored entry sequence with one set-based insert.
async fn replace_definition_entries(
    tx: &Transaction<'_>,
    definition_id: i32,
    entries: &[AuthoredEntryWrite],
) -> Result<(), ApiError> {
    tx.execute(
        "DELETE FROM global_cbl_definition_entries WHERE definition_id = $1",
        &[&definition_id],
    )
    .await
    .map_err(db::query_error)?;
    let positions: Vec<i32> = (0..entries.len() as i32).collect();
    let externals: Vec<i32> = entries
        .iter()
        .map(|entry| entry.external_issue_identity_id.unwrap_or(0))
        .collect();
    let issue_ids: Vec<i32> = entries
        .iter()
        .map(|entry| entry.issue_id.unwrap_or(0))
        .collect();
    let checkpoints: Vec<bool> = entries.iter().map(|entry| entry.is_checkpoint).collect();
    let targets: Vec<String> = entries
        .iter()
        .map(|entry| {
            serde_json::to_string(&entry.checkpoint_target_issue_ids)
                .unwrap_or_else(|_| "[]".to_string())
        })
        .collect();
    let gates: Vec<String> = entries.iter().map(|entry| entry.gate.clone()).collect();
    tx.execute(
        r#"INSERT INTO global_cbl_definition_entries
             (definition_id, "position", issue_id, external_issue_identity_id,
              is_checkpoint, checkpoint_target_issue_ids, gate, created_at)
           SELECT $1, pos, NULLIF(issue_id, 0), NULLIF(external, 0), is_cp,
                  targets::json, gate::varchar(14), NOW()
           FROM unnest($2::int[], $3::int[], $4::int[], $5::bool[], $6::text[], $7::text[])
             AS e(pos, issue_id, external, is_cp, targets, gate)"#,
        &[
            &definition_id,
            &positions,
            &issue_ids,
            &externals,
            &checkpoints,
            &targets,
            &gates,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Trusted authored edit (#6288): lock the definition, fence on the expected
/// revision, apply authored fields, then propagate into every adopter's
/// participation in deterministic reader order. Personal state (skipped
/// entries, overlap decisions) is preserved by the participation rebuild;
/// any cycle a propagation would create aborts the whole edit.
pub(crate) async fn edit_definition(
    state: &Arc<AppState>,
    editor: AuthenticatedUser,
    definition_id: i32,
    expected_revision: &str,
    name: Option<String>,
    description: Option<Option<String>>,
    mode: Option<String>,
    entries: Option<Vec<AuthoredEntryWrite>>,
) -> Result<EditOutcome, ApiError> {
    let new_name = name.as_deref().map(validate_name).transpose()?;
    let new_mode = mode
        .as_deref()
        .map(|value| validate_mode(Some(value)))
        .transpose()?;
    if let Some(some_entries) = entries.as_deref() {
        validate_entry_writes(some_entries)?;
    }

    let mut connection = db::checkout(state).await?;
    let tx = connection
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    // Lock order (deadlock-free across adopt/edit/remove): definition row,
    // then per-reader advisory locks in ascending user order, then that
    // reader's participation rows.
    let (snapshot, current_revision) = load_snapshot(&tx, definition_id, true)
        .await?
        .ok_or_else(not_found)?;
    if snapshot.authority_user_id != editor.id() {
        return Err(ApiError::Forbidden(
            "Only the definition authority may edit this definition".to_string(),
        ));
    }
    if current_revision != expected_revision.trim() {
        return Err(ApiError::structured(
            axum::http::StatusCode::CONFLICT,
            json!({
                "code": "global_cbl_definition_revision_conflict",
                "message": "The definition changed since it was read; reload it before editing",
                "definition_id": definition_id,
                "current_revision": current_revision,
            }),
        ));
    }
    if let Some(some_entries) = entries.as_deref() {
        validate_entry_references(&tx, editor.id(), some_entries).await?;
    }

    let final_name = new_name.unwrap_or_else(|| snapshot.name.clone());
    let final_description = match &description {
        Some(Some(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(None) => None,
        None => snapshot.description.clone(),
    };
    let final_mode = new_mode.unwrap_or_else(|| snapshot.mode.clone());
    let updated = tx
        .query_one(
            "UPDATE global_cbl_definitions \
             SET name = $2, description = $3, mode = $4, updated_at = clock_timestamp() \
             WHERE id = $1 RETURNING updated_at::text",
            &[&definition_id, &final_name, &final_description, &final_mode],
        )
        .await
        .map_err(db::query_error)?;
    let revision: String = updated.get(0);

    if let Some(some_entries) = entries.as_deref() {
        replace_definition_entries(&tx, definition_id, some_entries).await?;
    }
    let (updated_snapshot, _) = load_snapshot(&tx, definition_id, false)
        .await?
        .ok_or_else(not_found)?;

    // Adopters in deterministic order; advisory lock precedes each reader's
    // row locks, matching the canonical Reading List writer order.
    let adopters = tx
        .query(
            "SELECT id, user_id, custom_cbl_list_id \
             FROM global_cbl_definition_adoptions \
             WHERE definition_id = $1 ORDER BY user_id, id",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut propagated: i32 = 0;
    for adopter in &adopters {
        let adoption_id: i32 = adopter.get(0);
        let adopter_user_id: i32 = adopter.get(1);
        let list_id: i32 = adopter.get(2);
        lock_reader(&tx, adopter_user_id).await?;
        let still_adopted = tx
            .query_opt(
                "SELECT id FROM global_cbl_definition_adoptions \
                 WHERE id = $1 AND definition_id = $2 FOR UPDATE",
                &[&adoption_id, &definition_id],
            )
            .await
            .map_err(db::query_error)?;
        if still_adopted.is_none() {
            continue;
        }
        let list_row = tx
            .query_opt(
                "SELECT id FROM custom_cbl_lists WHERE id = $1 AND user_id = $2 FOR UPDATE",
                &[&list_id, &adopter_user_id],
            )
            .await
            .map_err(db::query_error)?;
        if list_row.is_none() {
            continue;
        }
        participation::rebuild_participation(&tx, adopter_user_id, list_id, &updated_snapshot)
            .await?;
        crate::reading_list::graph_preflight(&tx, AuthenticatedUser::from_id(adopter_user_id))
            .await?;
        propagated += 1;
    }

    tx.commit().await.map_err(db::query_error)?;
    Ok(EditOutcome {
        revision,
        propagated_adoption_count: propagated,
    })
}
