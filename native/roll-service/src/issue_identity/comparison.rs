use super::*;

// ---------------------------------------------------------------------------
// Compare / candidates / adoption-plan / adoption-commit (remaining #4843 ops)
// ---------------------------------------------------------------------------


#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CblSourceComparisonRequest {
    pub comicvine_issue_ids: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CblSourceComparisonMatch {
    pub list_id: i32,
    pub list_name: String,
    pub source_path: String,
    pub source_repository: String,
    pub source_ref: String,
    pub revision_sha: String,
    pub declared_issue_count: Option<i32>,
    pub entries_total: i32,
    pub distinct_source_issues: i32,
    pub matched_input_count: i32,
    pub input_total: i32,
    pub matched_occurrence_count: i32,
    pub duplicate_match_count: i32,
    pub source_only_issue_count: i32,
    pub input_coverage_percentage: i32,
    pub source_coverage_percentage: i32,
    pub order_status: String,
    pub order_pair_count: i32,
    pub order_disagreement_count: i32,
    /// Exact/adaptation/incomplete classification of the ordered occurrence
    /// sequences (not just distinct-ID coverage).
    pub classification: String,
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
    pub list_conflict_occurrence_count: i32,
    pub source_unresolved_occurrence_count: i32,
    /// Relationship to the owned list's stored source link:
    /// `linked_current_revision`, `linked_revision_changed`, or `unlinked`.
    pub source_link_status: String,
    pub matched_input_ids: Vec<String>,
    pub missing_input_ids: Vec<String>,
    pub score: i32,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CblSourceComparisonResponse {
    pub comicvine_issue_ids: Vec<String>,
    pub input_total: i32,
    pub candidates_total: i32,
    pub candidates: Vec<CblSourceComparisonMatch>,
}

#[derive(Debug, Deserialize)]
pub struct CompareQueryParams {
    #[serde(default)]
    pub limit: Option<String>,
}

pub(super) fn normalize_comparison_ids(raw: Vec<String>) -> Result<Vec<String>, Vec<ValidationErrorItem>> {
    // Mirrors Pydantic field_validator normalize_issue_ids for CBLSourceComparisonRequest
    let mut normalized = Vec::new();
    let mut seen = HashSet::new();
    for v in raw {
        let issue_id = v.trim().to_string();
        if issue_id.is_empty() {
            return Err(vec![ValidationErrorItem {
                error_type: "value_error".to_string(),
                loc: vec!["body".to_string(), "comicvine_issue_ids".to_string()],
                msg: "Value error, comicvine_issue_ids must not contain blank values".to_string(),
                input: JsonValue::Array(vec![]),
                ctx: Some(serde_json::json!({"error": {}})),
            }]);
        }
        if issue_id.chars().count() > 100 {
            return Err(vec![ValidationErrorItem {
                error_type: "value_error".to_string(),
                loc: vec!["body".to_string(), "comicvine_issue_ids".to_string()],
                msg: "Value error, comicvine_issue_ids entries must be at most 100 characters"
                    .to_string(),
                input: JsonValue::Array(vec![]),
                ctx: Some(serde_json::json!({"error": {}})),
            }]);
        }
        if seen.insert(issue_id.clone()) {
            normalized.push(issue_id);
        }
    }
    Ok(normalized)
}

/// Shared implementation behind the canonical v2 CBL source comparison custom
/// method (`POST /api/v2/cblSources:compare`, #6499). Validates the request,
/// then reuses `compute_source_comparison`.
///
/// The v1 `POST /api/v1/issue-identity/cbl-sources/compare` alias was retired
/// in #6502; only this shared implementation remains, reached from the v2
/// handler in `cbl_sources_v2::compare`.
#[instrument(skip(state, payload))]
pub(crate) async fn compare_cbl_sources_shared(
    state: Arc<AppState>,
    params: CompareQueryParams,
    payload: CblSourceComparisonRequest,
) -> Result<CblSourceComparisonResponse, IdentityError> {
    let limit = match parse_int("limit", params.limit.as_deref(), 50, 1, 100) {
        Ok(limit) => limit,
        Err(errors) => return Err(IdentityError::Validation(errors)),
    };

    if payload.comicvine_issue_ids.is_empty() {
        return Err(IdentityError::Validation(vec![ValidationErrorItem {
            error_type: "too_short".to_string(),
            loc: vec!["body".to_string(), "comicvine_issue_ids".to_string()],
            msg: "List should have at least 1 item after validation, not 0".to_string(),
            input: JsonValue::Array(vec![]),
            ctx: Some(serde_json::json!({"field_type":"List","min_length":1,"actual_length":0})),
        }]));
    }
    if payload.comicvine_issue_ids.len() > 1000 {
        return Err(IdentityError::Validation(vec![ValidationErrorItem {
            error_type: "too_long".to_string(),
            loc: vec!["body".to_string(), "comicvine_issue_ids".to_string()],
            msg: "List should have at most 1000 items after validation, not more".to_string(),
            input: JsonValue::Array(vec![]),
            ctx: Some(
                serde_json::json!({"field_type":"List","max_length":1000,"actual_length": payload.comicvine_issue_ids.len()}),
            ),
        }]));
    }

    let input_ids = match normalize_comparison_ids(payload.comicvine_issue_ids) {
        Ok(ids) => ids,
        Err(errors) => return Err(IdentityError::Validation(errors)),
    };

    if input_ids.is_empty() {
        return Ok(CblSourceComparisonResponse {
            comicvine_issue_ids: vec![],
            input_total: 0,
            candidates_total: 0,
            candidates: vec![],
        });
    }

    let pool = checkout(&state).await?;
    let input = SourceComparisonInput {
        occurrences: input_ids.iter().cloned().map(Some).collect(),
        distinct_ids: input_ids,
        ..SourceComparisonInput::default()
    };
    compute_source_comparison(&pool, &input, limit)
        .await
        .map_err(IdentityError::Api)
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CblReadingListInputEntry {
    pub position: i32,
    pub issue_id: i32,
    pub series_name: String,
    pub issue_number: String,
    pub comicvine_issue_id: Option<String>,
    pub comicvine_issue_ids: Vec<String>,
    pub identity_status: String,
}

/// Ordered input for a CBL source comparison. `distinct_ids` drives coverage
/// and ranking; `occurrences` preserves the complete list sequence (including
/// repeats) so exactness is certified on occurrences, not distinct IDs.
#[derive(Debug, Clone, Default)]
pub(crate) struct SourceComparisonInput {
    pub distinct_ids: Vec<String>,
    /// One item per Reading List occurrence. `None` marks an occurrence whose
    /// ComicVine identity is missing or conflicting.
    pub occurrences: Vec<Option<String>>,
    /// Occurrences on the list side that had more than one confirmed identity.
    pub conflict_occurrences: i32,
    /// Stored source revision per linked CBL source list id.
    pub linked_source_revisions: HashMap<i32, String>,
}
