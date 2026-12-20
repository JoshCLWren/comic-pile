//! Shared-definition reads and trusted authored edits for global CBLs (#6288).
//!
//! Handlers stay thin (see `api`); definition rules, revision fencing, and
//! template transactions live here. SQL is confined to this module and the
//! `participation` projection builder, and every multi-row read or write is a
//! single set-based statement — never per-row queries in a loop over entries.

use crate::{db, ApiError, AppState};
use serde_json::Value;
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
    "mode",
    "entries.position",
    "entries.issue_id",
    "entries.is_checkpoint",
    "entries.checkpoint_target_issue_ids",
    "entries.gate",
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
    pub my_issue_id: Option<i32>,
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
    /// Shared-catalog path of the linked source list, when source-backed.
    pub source_path: Option<String>,
    /// Repository the linked source came from, when source-backed.
    pub source_repository: Option<String>,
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

/// Frozen definition header used to (re)build participation projections.
/// Entries are resolved live from the database by the projection builder,
/// so the snapshot carries only the authored header fields.
#[derive(Debug, Clone)]
pub(crate) struct DefinitionSnapshot {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub authority_user_id: i32,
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
    pub propagated_adoption_count: i32,
}

const SUMMARY_SELECT: &str = r#"
SELECT d.id, d.definition_key, d.name, d.description, d.mode,
       d.authority_user_id, d.authority_custom_cbl_list_id,
       d.source_cbl_source_list_id, d.source_revision_sha, d.source_content_hash,
       d.updated_at::text, d.created_at::text,
       (SELECT count(*)::int FROM global_cbl_definition_entries e WHERE e.definition_id = d.id),
       (SELECT count(DISTINCT a.user_id)::int FROM global_cbl_definition_adoptions a WHERE a.definition_id = d.id),
       my.id, COALESCE(my.custom_cbl_list_id, authored.id),
       (SELECT count(*)::int FROM custom_cbl_entries ce WHERE ce.list_id = COALESCE(my.custom_cbl_list_id, authored.id)),
       (SELECT count(*)::int FROM global_cbl_definition_unresolved_references ur
         WHERE ur.custom_cbl_list_id = COALESCE(my.custom_cbl_list_id, authored.id)
           AND ur.evidence_json->>'scope' = 'adopter_participation'),
       sl.source_path, s.repository
FROM global_cbl_definitions d
LEFT JOIN LATERAL (
    SELECT a.id, a.custom_cbl_list_id
    FROM global_cbl_definition_adoptions a
    WHERE a.definition_id = d.id AND a.user_id = $1
    ORDER BY a.id
    LIMIT 1
) my ON TRUE
LEFT JOIN custom_cbl_lists authored
  ON authored.id = d.authority_custom_cbl_list_id AND authored.user_id = $1
LEFT JOIN cbl_source_lists sl ON sl.id = d.source_cbl_source_list_id
LEFT JOIN cbl_sources s ON s.id = sl.source_id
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
        source_path: row.get(18),
        source_repository: row.get(19),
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
WITH my_issues AS MATERIALIZED (
    SELECT DISTINCT i.id FROM custom_cbl_entries c
    JOIN custom_cbl_lists l ON l.id = c.list_id AND l.user_id = $2
    JOIN issues i ON i.id = c.issue_id AND i.merged_into_issue_id IS NULL
    JOIN threads t ON t.id = i.thread_id AND t.user_id = $2
    WHERE c.list_id = $3
), my_identities AS (
    SELECT m.external_identity_id, MIN(i.id) AS issue_id
    FROM my_issues i JOIN issue_external_identity_mappings m ON m.issue_id = i.id
    WHERE m.status = 'confirmed'
    GROUP BY m.external_identity_id HAVING COUNT(DISTINCT i.id) = 1
)
SELECT e.id, e."position", e.issue_id, e.external_issue_identity_id, e.is_checkpoint,
       e.checkpoint_target_issue_ids::text, e.gate, COALESCE(mapped.issue_id, direct.id)
FROM global_cbl_definition_entries e
LEFT JOIN my_identities mapped ON mapped.external_identity_id = e.external_issue_identity_id
LEFT JOIN my_issues direct ON e.external_issue_identity_id IS NULL AND direct.id = e.issue_id
WHERE e.definition_id = $1 ORDER BY e."position", e.id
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
            my_issue_id: row.get(7),
        })
        .collect()
}

pub(crate) fn not_found() -> ApiError {
    ApiError::NotFound("Global CBL definition not found".to_string())
}

/// List one bounded page of shared definitions with the caller's adoption
/// state folded in. A non-empty `search` matches the definition name literally
/// and case-insensitively. Unless `include_mine` is true, definitions the
/// caller follows (an adoption row) or has a live personal original (a
/// relationship resolved by owner independently of the adoption join) are
/// excluded before the page bound so the caller sees new-to-them orders with no
/// stale page count or empty first page (#7355). Administrative authority or
/// having imported a public source alone does not mark a list as theirs.
/// Ordering is `(lower(name), id)`; `after` continues strictly past the last
/// served row, and the unique id makes the order total (#7605).
pub(crate) async fn load_summaries(
    state: &Arc<AppState>,
    user_id: i32,
    search: Option<&str>,
    include_mine: bool,
    after: Option<(&str, i32)>,
    limit: i32,
) -> Result<Vec<DefinitionSummaryRecord>, ApiError> {
    let conn = db::checkout(state).await?;
    let limit = i64::from(limit);
    let (after_name, after_id) = match after {
        Some((name, id)) => (Some(name.to_string()), id),
        None => (None, 0),
    };
    let rows = conn
        .query(
            &format!(
                "{SUMMARY_SELECT} \
                 WHERE ($2::text IS NULL OR strpos(lower(d.name), lower($2::text)) > 0) \
                   AND ($5::bool OR NOT (my.id IS NOT NULL OR authored.id IS NOT NULL)) \
                   AND ($6::text IS NULL OR (lower(d.name), d.id) > (lower($6::text), $7::int)) \
                 ORDER BY lower(d.name), d.id LIMIT $3"
            ),
            &[
                &user_id,
                &search,
                &limit,
                &include_mine,
                &after_name,
                &after_id,
            ],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows.iter().map(summary_from_row).collect())
}

/// Resolve the shared definition for one owned participation (Reading List)
/// by exact participation ID (#6943), instead of scanning catalog pages for
/// the caller's adoption.
///
/// Returns `Ok(None)` when the list is not the caller's (the HTTP layer maps
/// this to 404, so another reader's participation is indistinguishable from a
/// missing list), `Ok(Some(None))` when the caller owns the list but it has
/// no adoption row (an unlinked legacy list: explicit absence, never a
/// fabricated definition identity), and `Ok(Some(Some(summary)))` for the
/// linked definition. The adoption's unique `custom_cbl_list_id` makes this
/// an indexed point lookup, independent of catalog size or page position.
pub(crate) async fn load_summary_by_participation(
    state: &Arc<AppState>,
    user_id: i32,
    list_id: i32,
) -> Result<Option<Option<DefinitionSummaryRecord>>, ApiError> {
    let conn = db::checkout(state).await?;
    let owned = conn
        .query_opt(
            "SELECT 1 FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    if owned.is_none() {
        return Ok(None);
    }
    let row = conn
        .query_opt(
            &format!(
                "{SUMMARY_SELECT} WHERE EXISTS (\
                     SELECT 1 FROM global_cbl_definition_adoptions a \
                     WHERE a.definition_id = d.id AND a.user_id = $1 \
                       AND a.custom_cbl_list_id = $2)"
            ),
            &[&user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(Some(row.map(|row| summary_from_row(&row))))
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
        .query(
            ENTRY_SELECT,
            &[&definition_id, &user_id, &summary.my_custom_cbl_list_id],
        )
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

pub(crate) async fn load_snapshot(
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
                        updated_at::text \
                 FROM global_cbl_definitions WHERE id = $1{lock}"
            ),
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let revision: String = row.get(5);
    Ok(Some((
        DefinitionSnapshot {
            id: row.get(0),
            name: row.get(1),
            description: row.get(2),
            mode: row.get(3),
            authority_user_id: row.get(4),
        },
        revision,
    )))
}
