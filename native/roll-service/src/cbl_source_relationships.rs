//! Existing Reading List relationships for one shared CBL source (#6946).
//!
//! `GET /api/v2/cblSources/{source_id}/readingListRelationships` extends the
//! source detail and adoption-preview read path: before a reader adopts a
//! source, it reports which of the reader's own adopted shared definitions
//! already match or overlap that source. It reuses the ordered occurrence
//! classification from the Reading List candidate comparison (#6942), the
//! stored source links and the canonical adoption records. Read-only: it never
//! links, adopts, or changes a definition, history, rating, queue or Roll.
//!
//! The reads are bounded and set-based: one source read, one candidate read of
//! the caller's adoptions that share a resolved identity or carry an explicit
//! link, and one confirmed-identity read for unresolved definition entries.
//! Only the caller's own participations are ever returned.

use crate::{
    auth::AuthenticatedUser, db, issue_identity, preview_validation::parse_path_int, ApiError,
    AppState,
};
use axum::{
    extract::{rejection::PathRejection, Path, State},
    Json,
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use utoipa::ToSchema;

/// Most relationships returned for one source. A reader rarely holds more
/// than a handful of overlapping participations; the cap keeps the read bounded.
const MAX_RELATIONSHIPS: usize = 50;

/// One of the caller's existing Reading List participations related to the source.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CblSourceReadingListRelationship {
    /// Shared definition the caller adopted.
    pub definition_id: i32,
    /// The caller's own Reading List (participation) for that definition.
    pub reading_list_id: i32,
    pub reading_list_name: String,
    /// `exact`, `adaptation`, `incomplete`, or `unrelated` (only when explicitly linked).
    pub relationship: String,
    /// Occurrence order relationship: `exact`, `reordered`, `partial`,
    /// `disjoint`, or `incomplete`.
    pub occurrence_status: String,
    pub list_occurrence_count: i32,
    pub source_occurrence_count: i32,
    /// Length of the longest common ordered occurrence subsequence.
    pub ordered_common_occurrence_count: i32,
    pub list_only_occurrence_count: i32,
    pub source_only_occurrence_count: i32,
    pub repeated_list_occurrence_count: i32,
    pub repeated_source_occurrence_count: i32,
    pub list_unresolved_occurrence_count: i32,
    pub source_unresolved_occurrence_count: i32,
    /// True when the definition or the caller's list stores a link to this source.
    pub explicitly_linked: bool,
    /// `linked_current_revision`, `linked_revision_changed`, or `unlinked`.
    pub source_link_status: String,
}

/// Existing Reading List relationships for one active CBL source.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CblSourceReadingListRelationshipsResponse {
    pub source_id: i32,
    pub source_revision_sha: String,
    pub source_occurrence_count: i32,
    /// Exact matches first, then by ordered common occurrences.
    pub relationships: Vec<CblSourceReadingListRelationship>,
}

/// Report the caller's existing Reading List participations that match,
/// overlap or are explicitly linked to one shared CBL source.
#[utoipa::path(
    get,
    path = "/api/v2/cblSources/{source_id}/readingListRelationships",
    operation_id = "get_cbl_source_reading_list_relationships",
    tag = "cbl-sources",
    params(("source_id" = i32, Path, description = "Shared catalog source list id")),
    responses(
        (status = 200, description = "The caller's existing Reading List relationships to the source", body = CblSourceReadingListRelationshipsResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Source not found or not active"),
        (status = 422, description = "Invalid source id"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_reading_list_relationships(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    source_id: Result<Path<String>, PathRejection>,
) -> Result<Json<CblSourceReadingListRelationshipsResponse>, ApiError> {
    let raw_id = parse_path_int(source_id)?;
    let not_found =
        || ApiError::NotFound(format!("CBL source list {raw_id} not found or not active"));
    let source_id = i32::try_from(raw_id).map_err(|_| not_found())?;
    let conn = db::checkout(&state).await?;

    let source_row = conn
        .query_opt(
            "SELECT l.revision_sha, \
                    COALESCE(array_agg(ei.external_id ORDER BY e.position ASC, e.id ASC) \
                             FILTER (WHERE e.id IS NOT NULL), ARRAY[]::text[]) \
             FROM cbl_source_lists l \
             LEFT JOIN cbl_source_entries e ON e.list_id = l.id \
             LEFT JOIN external_identities ei ON ei.id = e.external_issue_identity_id \
                   AND ei.provider = 'comicvine' AND ei.entity_type = 'issue' \
             WHERE l.id = $1 AND l.active \
             GROUP BY l.id, l.revision_sha",
            &[&source_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(not_found)?;
    let source_revision: String = source_row.get(0);
    let source_occurrences: Vec<Option<String>> = source_row.get(1);
    let source_ids: Vec<String> = source_occurrences
        .iter()
        .flatten()
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    // The caller's adoptions that share a resolved identity with the source or
    // store an explicit link to it. Definition entries are aggregated in order.
    let candidate_rows = conn
        .query(
            "WITH related AS ( \
                 SELECT DISTINCT de.definition_id FROM global_cbl_definition_entries de \
                 JOIN external_identities ei ON ei.id = de.external_issue_identity_id \
                 WHERE ei.provider = 'comicvine' AND ei.entity_type = 'issue' \
                   AND ei.external_id = ANY($3::text[]) \
                 UNION SELECT DISTINCT de.definition_id FROM global_cbl_definition_entries de \
                 JOIN issue_external_identity_mappings m \
                   ON m.issue_id = de.issue_id AND m.status = 'confirmed' \
                 JOIN external_identities ei ON ei.id = m.external_identity_id \
                 JOIN issues i ON i.id = de.issue_id \
                 JOIN threads t ON t.id = i.thread_id AND t.user_id = $2 \
                 WHERE de.external_issue_identity_id IS NULL \
                   AND ei.provider = 'comicvine' AND ei.entity_type = 'issue' \
                   AND ei.external_id = ANY($3::text[]) \
                 UNION SELECT id FROM global_cbl_definitions WHERE source_cbl_source_list_id = $1 \
                 UNION SELECT definition_id FROM global_cbl_definition_source_links \
                       WHERE cbl_source_list_id = $1 \
                 UNION SELECT a.definition_id FROM custom_cbl_source_links sl \
                       JOIN global_cbl_definition_adoptions a \
                         ON a.custom_cbl_list_id = sl.custom_cbl_list_id AND a.user_id = sl.user_id \
                       WHERE sl.cbl_source_list_id = $1 AND sl.user_id = $2 \
             ) \
             SELECT a.definition_id, a.custom_cbl_list_id, l.name, \
                    COALESCE(array_agg(e.issue_id ORDER BY e.position ASC, e.id ASC) \
                             FILTER (WHERE e.id IS NOT NULL), ARRAY[]::int[]), \
                    COALESCE(array_agg(ei.external_id ORDER BY e.position ASC, e.id ASC) \
                             FILTER (WHERE e.id IS NOT NULL), ARRAY[]::text[]), \
                    (SELECT sl.source_revision_sha FROM custom_cbl_source_links sl \
                      WHERE sl.custom_cbl_list_id = a.custom_cbl_list_id AND sl.user_id = $2 \
                        AND sl.cbl_source_list_id = $1 LIMIT 1), \
                    (SELECT dl.source_revision_sha FROM global_cbl_definition_source_links dl \
                      WHERE dl.definition_id = a.definition_id AND dl.cbl_source_list_id = $1 LIMIT 1), \
                    (SELECT d.source_revision_sha FROM global_cbl_definitions d \
                      WHERE d.id = a.definition_id AND d.source_cbl_source_list_id = $1) \
             FROM global_cbl_definition_adoptions a \
             JOIN related r ON r.definition_id = a.definition_id \
             JOIN custom_cbl_lists l ON l.id = a.custom_cbl_list_id AND l.user_id = $2 \
             LEFT JOIN global_cbl_definition_entries e ON e.definition_id = a.definition_id \
             LEFT JOIN external_identities ei ON ei.id = e.external_issue_identity_id \
                   AND ei.provider = 'comicvine' AND ei.entity_type = 'issue' \
             WHERE a.user_id = $2 \
             GROUP BY a.definition_id, a.custom_cbl_list_id, l.name",
            &[&source_id, &user.id(), &source_ids],
        )
        .await
        .map_err(db::query_error)?;

    // A definition entry without a canonical identity falls back to the
    // caller's own confirmed mapping for that issue, as the candidate
    // comparison does. One read for every unresolved entry.
    let unresolved_issue_ids: Vec<i32> = candidate_rows
        .iter()
        .flat_map(|row| {
            let issues: Vec<Option<i32>> = row.get(3);
            let canonical: Vec<Option<String>> = row.get(4);
            issues
                .into_iter()
                .zip(canonical)
                .filter_map(|(issue, identity)| identity.is_none().then_some(issue).flatten())
                .collect::<Vec<_>>()
        })
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut confirmed: HashMap<i32, Vec<String>> = HashMap::new();
    if !unresolved_issue_ids.is_empty() {
        let rows = conn
            .query(
                "SELECT m.issue_id, ei.external_id \
                 FROM issue_external_identity_mappings m \
                 JOIN external_identities ei ON ei.id = m.external_identity_id \
                 JOIN issues i ON i.id = m.issue_id \
                 JOIN threads t ON t.id = i.thread_id \
                 WHERE t.user_id = $1 AND m.issue_id = ANY($2::int[]) \
                   AND m.status = 'confirmed' \
                   AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'",
                &[&user.id(), &unresolved_issue_ids],
            )
            .await
            .map_err(db::query_error)?;
        for row in rows {
            confirmed.entry(row.get(0)).or_default().push(row.get(1));
        }
    }

    let mut relationships: Vec<CblSourceReadingListRelationship> = candidate_rows
        .iter()
        .filter_map(|row| {
            let issues: Vec<Option<i32>> = row.get(3);
            let canonical: Vec<Option<String>> = row.get(4);
            let occurrences = definition_occurrences(&issues, canonical, &confirmed);
            let stored_revision = [row.get::<_, Option<String>>(5), row.get(6), row.get(7)]
                .into_iter()
                .flatten()
                .next();
            relationship(
                row.get(0),
                row.get(1),
                row.get(2),
                &occurrences,
                &source_occurrences,
                stored_revision.as_deref(),
                &source_revision,
            )
        })
        .collect();
    relationships.sort_by(|a, b| {
        (b.relationship == "exact")
            .cmp(&(a.relationship == "exact"))
            .then(
                b.ordered_common_occurrence_count
                    .cmp(&a.ordered_common_occurrence_count),
            )
            .then(a.reading_list_id.cmp(&b.reading_list_id))
    });
    relationships.truncate(MAX_RELATIONSHIPS);

    Ok(Json(CblSourceReadingListRelationshipsResponse {
        source_id,
        source_revision_sha: source_revision,
        source_occurrence_count: source_occurrences.len() as i32,
        relationships,
    }))
}

/// The definition's ordered occurrences: the canonical identity, else exactly
/// one confirmed mapping. Missing or conflicting mappings stay unresolved.
fn definition_occurrences(
    issues: &[Option<i32>],
    canonical: Vec<Option<String>>,
    confirmed: &HashMap<i32, Vec<String>>,
) -> Vec<Option<String>> {
    canonical
        .into_iter()
        .zip(issues)
        .map(|(identity, issue)| {
            identity.or_else(
                || match issue.and_then(|id| confirmed.get(&id)).map(Vec::as_slice) {
                    Some([only]) => Some(only.clone()),
                    _ => None,
                },
            )
        })
        .collect()
}

/// Classify one participation against the source. An unrelated sequence is
/// reported only when an explicit link names the source.
fn relationship(
    definition_id: i32,
    reading_list_id: i32,
    reading_list_name: String,
    list: &[Option<String>],
    source: &[Option<String>],
    stored_revision: Option<&str>,
    source_revision: &str,
) -> Option<CblSourceReadingListRelationship> {
    let comparison = issue_identity::compare_occurrences(list, source);
    let source_link_status = match stored_revision {
        Some(revision) if revision == source_revision => "linked_current_revision",
        Some(_) => "linked_revision_changed",
        None => "unlinked",
    };
    let explicitly_linked = stored_revision.is_some();
    if comparison.classification == "unrelated" && !explicitly_linked {
        return None;
    }
    Some(CblSourceReadingListRelationship {
        definition_id,
        reading_list_id,
        reading_list_name,
        relationship: comparison.classification.to_string(),
        occurrence_status: comparison.occurrence_status.to_string(),
        list_occurrence_count: list.len() as i32,
        source_occurrence_count: source.len() as i32,
        ordered_common_occurrence_count: comparison.common,
        list_only_occurrence_count: comparison.list_only,
        source_only_occurrence_count: comparison.source_only,
        repeated_list_occurrence_count: comparison.repeated_list,
        repeated_source_occurrence_count: comparison.repeated_source,
        list_unresolved_occurrence_count: comparison.unresolved_list,
        source_unresolved_occurrence_count: comparison.unresolved_source,
        explicitly_linked,
        source_link_status: source_link_status.to_string(),
    })
}

pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(get_reading_list_relationships))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seq(items: &[&str]) -> Vec<Option<String>> {
        items.iter().map(|item| Some((*item).to_string())).collect()
    }

    #[test]
    fn unlinked_unrelated_participation_is_left_out() {
        let found = relationship(1, 2, "L".into(), &seq(&["a"]), &seq(&["b"]), None, "r");
        assert!(found.is_none());
    }

    #[test]
    fn linked_participation_is_reported_regardless_of_revision() {
        let found = relationship(
            1,
            2,
            "L".into(),
            &seq(&["a"]),
            &seq(&["b"]),
            Some("old"),
            "new",
        )
        .expect("explicit link is always reported");
        assert_eq!(found.relationship, "unrelated");
        assert!(found.explicitly_linked);
        assert_eq!(found.source_link_status, "linked_revision_changed");
    }

    #[test]
    fn conflicting_confirmed_mapping_stays_unresolved() {
        let mut confirmed = HashMap::new();
        confirmed.insert(10, vec!["x".to_string(), "y".to_string()]);
        confirmed.insert(11, vec!["z".to_string()]);
        let occurrences = definition_occurrences(
            &[Some(10), Some(11), None],
            vec![None, None, None],
            &confirmed,
        );
        assert_eq!(occurrences, vec![None, Some("z".to_string()), None]);
    }

    #[test]
    fn relationships_are_registered_from_their_handler() {
        let doc = contract_routes().into_openapi();
        let path = doc
            .paths
            .paths
            .get("/api/v2/cblSources/{source_id}/readingListRelationships")
            .expect("relationships path registered");
        let get = path.get.as_ref().expect("GET registered");
        assert_eq!(
            get.operation_id.as_deref(),
            Some("get_cbl_source_reading_list_relationships")
        );
    }
}
