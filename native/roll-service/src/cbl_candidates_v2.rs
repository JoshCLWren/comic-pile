//! GET /api/v2/reading-lists/{list_id}/cblCandidates — bounded, paginated
//! collection of ranked CBL source candidates for an owned Reading List (#6500).
//!
//! Reuses the shared comparison logic in `issue_identity` so the ranking and
//! validation stay identical to `POST /api/v2/cblSources:compare`. The v1
//! `GET /api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates`
//! alias was retired in #6502; this collection is its canonical replacement.

use crate::{auth::AuthenticatedUser, db, issue_identity, ApiError, AppState};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Query parameters for the CBL candidates collection (AIP-132 pagination).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ReadingListCblCandidatesQuery {
    /// Page size (1-100, default 50).
    #[serde(default)]
    pub page_size: Option<String>,
    /// Opaque continuation cursor.
    #[serde(default)]
    pub page_token: Option<String>,
}

/// One page of ranked CBL source candidates for a Reading List.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReadingListCblCandidatesResponse {
    pub list_id: i32,
    pub list_name: String,
    pub input_entry_count: i32,
    pub input_confirmed_total: i32,
    pub input_missing_count: i32,
    pub input_conflict_count: i32,
    pub input_ids: Vec<String>,
    pub entries: Vec<issue_identity::CblReadingListInputEntry>,
    /// Ranked CBL source candidates (paginated).
    pub candidates: Vec<issue_identity::CblSourceComparisonMatch>,
    /// Current page number (1-based).
    pub page: i64,
    /// Effective page size.
    pub page_size: i64,
    /// Total matching candidates across all pages.
    pub total: i64,
    /// Total pages for the current filter.
    pub total_pages: i64,
    /// Whether a next page exists.
    pub has_next: bool,
    /// Whether a previous page exists.
    pub has_previous: bool,
    /// Opaque cursor for the next page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
    /// Opaque cursor for the previous page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_page_token: Option<String>,
}

/// Opaque cursor for CBL candidates pagination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CblCandidatesPageCursor {
    p: i64,
    s: i64,
}

/// Pagination constants for CBL candidates.
const CBL_CANDIDATES_DEFAULT_PAGE_SIZE: i64 = 50;
const CBL_CANDIDATES_MAX_PAGE_SIZE: i64 = 100;

/// List ranked CBL source candidates for an owned Reading List.
///
/// AIP-132 bounded, paginated collection; reuses the v1 comparison logic from
/// `issue_identity`.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/cblCandidates",
    tag = "reading-lists",
    params(
        ("list_id" = i32, Path, description = "Owned Reading List identifier"),
        ("page_size" = Option<String>, Query, description = "Page size (1-100, default 50)"),
        ("page_token" = Option<String>, Query, description = "Opaque continuation cursor")
    ),
    responses(
        (status = 200, description = "Ranked CBL source candidates for the Reading List", body = ReadingListCblCandidatesResponse),
        (status = 400, description = "Invalid pagination parameter"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_reading_list_cbl_candidates(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
    Query(query): Query<ReadingListCblCandidatesQuery>,
) -> Result<Json<ReadingListCblCandidatesResponse>, ApiError> {
    // Parse and validate pagination parameters.
    let page_size = parse_bounded_page_size(query.page_size.as_deref())?;
    let cursor = parse_cbl_candidates_cursor(query.page_token.as_deref(), page_size)?;

    let conn = db::checkout(&state).await?;

    // Load the owned reading list (404 if not owned).
    let list_row = conn
        .query_opt(
            "SELECT id, name FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound(format!("Reading List {list_id} not found")))?;
    let list_name: String = list_row.get(1);

    // Load the reading list entries with their thread/issue info.
    let entry_rows = conn
        .query(
            r#"
        SELECT e.position, e.issue_id, t.title, i.issue_number
        FROM custom_cbl_entries e
        JOIN issues i ON i.id = e.issue_id
        JOIN threads t ON t.id = i.thread_id
        WHERE e.list_id = $1
        ORDER BY e.position ASC, e.id ASC
        "#,
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;

    // The canonical definition sequence, when this list is an adoption of a
    // shared CBL definition. Its entries carry canonical ComicVine identities
    // even when the local participation has no confirmed mapping yet.
    let definition_id: Option<i32> = conn
        .query_opt(
            "SELECT definition_id FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1 AND user_id = $2 ORDER BY id LIMIT 1",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| row.get(0));
    let definition_entries = if let Some(definition_id) = definition_id {
        conn.query(
            "SELECT e.issue_id, ei.external_id \
             FROM global_cbl_definition_entries e \
             LEFT JOIN external_identities ei ON ei.id = e.external_issue_identity_id \
                AND ei.provider = 'comicvine' AND ei.entity_type = 'issue' \
             WHERE e.definition_id = $1 ORDER BY e.position ASC, e.id ASC",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?
    } else {
        Vec::new()
    };

    let mut issue_ids: Vec<i32> = Vec::new();
    let mut seen_issue_ids: std::collections::HashSet<i32> = std::collections::HashSet::new();
    for issue_id in entry_rows
        .iter()
        .map(|row| row.get(1))
        .chain(definition_entries.iter().filter_map(|row| row.get(0)))
    {
        if seen_issue_ids.insert(issue_id) {
            issue_ids.push(issue_id);
        }
    }

    // Load confirmed ComicVine identities for the list's issues (owned by the user).
    let mut identities_by_issue: std::collections::HashMap<i32, Vec<String>> =
        std::collections::HashMap::new();
    if !issue_ids.is_empty() {
        let id_rows = conn
            .query(
                r#"
            SELECT m.issue_id, ei.external_id
            FROM issue_external_identity_mappings m
            JOIN external_identities ei ON ei.id = m.external_identity_id
            JOIN issues i ON i.id = m.issue_id
            JOIN threads t ON t.id = i.thread_id
            WHERE t.user_id = $1
              AND m.issue_id = ANY($2::int[])
              AND m.status = 'confirmed'
              AND ei.provider = 'comicvine'
              AND ei.entity_type = 'issue'
            ORDER BY i.position ASC, i.id ASC, ei.id ASC
            "#,
                &[&user.id(), &issue_ids],
            )
            .await
            .map_err(db::query_error)?;
        for row in id_rows {
            identities_by_issue
                .entry(row.get(0))
                .or_default()
                .push(row.get(1));
        }
    }

    // Build the input entries with identity status.
    let mut entries: Vec<issue_identity::CblReadingListInputEntry> = Vec::new();
    let mut input_ids: Vec<String> = Vec::new();
    let mut seen_input_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut missing_count = 0i32;
    let mut conflict_count = 0i32;

    for row in &entry_rows {
        let position: i32 = row.get(0);
        let issue_id: i32 = row.get(1);
        let series_name: String = row.get(2);
        let issue_number: String = row.get(3);
        let confirmed_ids = identities_by_issue
            .get(&issue_id)
            .cloned()
            .unwrap_or_default();
        let (identity_status, comicvine_issue_id) = if confirmed_ids.is_empty() {
            missing_count += 1;
            ("missing".to_string(), None)
        } else if confirmed_ids.len() == 1 {
            let id = confirmed_ids[0].clone();
            if seen_input_ids.insert(id.clone()) {
                input_ids.push(id.clone());
            }
            ("confirmed".to_string(), Some(id))
        } else {
            conflict_count += 1;
            ("conflict".to_string(), None)
        };
        entries.push(issue_identity::CblReadingListInputEntry {
            position,
            issue_id,
            series_name,
            issue_number,
            comicvine_issue_id,
            comicvine_issue_ids: confirmed_ids,
            identity_status,
        });
    }

    // Ordered occurrence sequence: canonical definition entries when adopted,
    // otherwise the owned list entries. Every occurrence stays in the sequence.
    let mut occurrences: Vec<Option<String>> = Vec::new();
    let mut conflict_occurrences = 0i32;
    if definition_id.is_some() && !definition_entries.is_empty() {
        for row in &definition_entries {
            let issue_id: Option<i32> = row.get(0);
            let canonical: Option<String> = row.get(1);
            let (resolved, conflict) = if canonical.is_some() {
                (canonical, false)
            } else {
                occurrence_identity(issue_id.and_then(|id| identities_by_issue.get(&id)))
            };
            if conflict {
                conflict_occurrences += 1;
            }
            occurrences.push(resolved);
        }
    } else {
        for row in &entry_rows {
            let issue_id: i32 = row.get(1);
            let (resolved, conflict) = occurrence_identity(identities_by_issue.get(&issue_id));
            if conflict {
                conflict_occurrences += 1;
            }
            occurrences.push(resolved);
        }
    }
    for id in occurrences.iter().flatten() {
        if seen_input_ids.insert(id.clone()) {
            input_ids.push(id.clone());
        }
    }

    // Existing source links carry the revision the list was adopted from, so a
    // linked revision change is distinguishable from unlinked similarity.
    let mut linked_source_revisions: std::collections::HashMap<i32, String> =
        std::collections::HashMap::new();
    let link_rows = conn
        .query(
            "SELECT cbl_source_list_id, source_revision_sha FROM custom_cbl_source_links \
             WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    for row in link_rows {
        linked_source_revisions.insert(row.get(0), row.get(1));
    }
    if let Some(definition_id) = definition_id {
        let global_links = conn
            .query(
                "SELECT cbl_source_list_id, source_revision_sha \
                 FROM global_cbl_definition_source_links WHERE definition_id = $1",
                &[&definition_id],
            )
            .await
            .map_err(db::query_error)?;
        for row in global_links {
            linked_source_revisions
                .entry(row.get(0))
                .or_insert(row.get(1));
        }
    }

    let comparison_input = issue_identity::SourceComparisonInput {
        distinct_ids: input_ids.clone(),
        occurrences,
        conflict_occurrences,
        linked_source_revisions,
    };

    // Compute ranked CBL source candidates using the shared comparison logic.
    let comparison =
        issue_identity::compute_source_comparison(&conn, &comparison_input, i64::MAX).await?;

    // Paginate the ranked candidates.
    let all_candidates = comparison.candidates;
    let total = all_candidates.len() as i64;
    let total_pages = if total == 0 {
        0
    } else {
        (total + page_size - 1) / page_size
    };
    let requested_page = cursor.as_ref().map_or(1, |c| c.p);
    let effective_page = if total > 0 && requested_page > total_pages {
        total_pages
    } else {
        requested_page
    };
    let offset = page_offset(effective_page, page_size)?;

    let candidates_page: Vec<issue_identity::CblSourceComparisonMatch> = all_candidates
        .into_iter()
        // Keyset conversion is owned by #7605 (CBL candidates paging).
        .skip(offset as usize)
        .take(page_size as usize)
        .collect();

    let next_page_token = (effective_page < total_pages).then(|| {
        encode_cbl_candidates_cursor(&CblCandidatesPageCursor {
            p: effective_page + 1,
            s: page_size,
        })
    });
    let previous_page_token = (effective_page > 1).then(|| {
        encode_cbl_candidates_cursor(&CblCandidatesPageCursor {
            p: effective_page - 1,
            s: page_size,
        })
    });

    Ok(Json(ReadingListCblCandidatesResponse {
        list_id,
        list_name,
        input_entry_count: entries.len() as i32,
        input_confirmed_total: input_ids.len() as i32,
        input_missing_count: missing_count,
        input_conflict_count: conflict_count,
        input_ids,
        entries,
        candidates: candidates_page,
        page: effective_page,
        page_size,
        total,
        total_pages,
        has_next: effective_page < total_pages,
        has_previous: effective_page > 1,
        next_page_token,
        previous_page_token,
    }))
}

/// Resolve one occurrence's identity, reporting a conflicting mapping instead
/// of silently choosing one of several confirmed ComicVine IDs.
fn occurrence_identity(confirmed: Option<&Vec<String>>) -> (Option<String>, bool) {
    match confirmed.map(Vec::as_slice) {
        Some([only]) => (Some(only.clone()), false),
        Some(many) if many.len() > 1 => (None, true),
        _ => (None, false),
    }
}

/// Parse and validate the `page_size` parameter.
fn parse_bounded_page_size(raw: Option<&str>) -> Result<i64, ApiError> {
    let Some(value) = raw else {
        return Ok(CBL_CANDIDATES_DEFAULT_PAGE_SIZE);
    };
    let parsed = value
        .parse::<i64>()
        .map_err(|_| ApiError::BadRequest("page_size must be an integer".to_string()))?;
    if !(1..=CBL_CANDIDATES_MAX_PAGE_SIZE).contains(&parsed) {
        return Err(ApiError::BadRequest(format!(
            "page_size must be between 1 and {CBL_CANDIDATES_MAX_PAGE_SIZE}"
        )));
    }
    Ok(parsed)
}

/// Parse and validate an opaque page cursor.
fn parse_cbl_candidates_cursor(
    token: Option<&str>,
    page_size: i64,
) -> Result<Option<CblCandidatesPageCursor>, ApiError> {
    let Some(token) = token.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let cursor: CblCandidatesPageCursor = decode_cbl_candidates_cursor(token)?;
    if cursor.s != page_size || cursor.p < 1 {
        return Err(ApiError::BadRequest(
            "Invalid CBL candidates page token".to_string(),
        ));
    }
    Ok(Some(cursor))
}

/// Encode a CBL candidates page cursor as an opaque base64url string.
fn encode_cbl_candidates_cursor(cursor: &CblCandidatesPageCursor) -> String {
    let bytes = serde_json::to_vec(cursor).unwrap_or_else(|_| Vec::new());
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Decode a CBL candidates page cursor from an opaque base64url string.
fn decode_cbl_candidates_cursor(token: &str) -> Result<CblCandidatesPageCursor, ApiError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(token)
        .map_err(|_| ApiError::BadRequest("Invalid CBL candidates page token".to_string()))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::BadRequest("Invalid CBL candidates page token".to_string()))
}

/// Calculate the SQL OFFSET for a 1-based page number.
fn page_offset(page: i64, page_size: i64) -> Result<i64, ApiError> {
    page.checked_sub(1)
        .and_then(|value| value.checked_mul(page_size))
        .ok_or_else(|| ApiError::BadRequest("Invalid CBL candidates page token".to_string()))
}

/// Same-path native contract document for the CBL candidates endpoint.
#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "ComicPile native Reading List CBL Candidates API",
        version = "1.0.0",
        description = "Generated contract for the Reading List CBL source candidates operation."
    ),
    components(schemas(
        ReadingListCblCandidatesQuery,
        ReadingListCblCandidatesResponse,
        crate::issue_identity::CblReadingListInputEntry,
        crate::issue_identity::CblSourceComparisonMatch,
    )),
    modifiers(&CblCandidatesSecurityAddon)
)]
pub(crate) struct CblCandidatesApi;

/// Mounts the CBL candidates collection from its annotated handler, so the
/// served route and the published contract are one declaration (#6760).
pub(crate) fn contract_routes(
) -> utoipa_axum::router::OpenApiRouter<std::sync::Arc<crate::AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(get_reading_list_cbl_candidates))
}

struct CblCandidatesSecurityAddon;

impl utoipa::Modify for CblCandidatesSecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "HTTPBearer",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::Http::new(
                        utoipa::openapi::security::HttpAuthScheme::Bearer,
                    ),
                ),
            );
        }
    }
}
