use super::*;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct CblListMeta {
    pub(crate) id: i32,
    pub(super) source_repository: String,
    pub(super) source_path: String,
    pub(crate) content_hash: String,
    pub(crate) revision_sha: String,
    pub(crate) name: String,
    pub(super) declared_issue_count: Option<i32>,
}

pub(crate) async fn load_active_cbl_list_meta<E: DbExec>(
    pool: &E,
    list_id: i32,
) -> Result<CblListMeta, ApiError> {
    let row = pool
        .run_query_opt(
            r#"
        SELECT csl.id, cs.repository, csl.source_path, csl.content_hash, csl.revision_sha, csl.name, csl.declared_issue_count
        FROM cbl_source_lists csl
        JOIN cbl_sources cs ON cs.id = csl.source_id
        WHERE csl.id = $1 AND csl.active = true
        "#,
            &[&list_id],
        )
        .await
        .map_err(|e| { tracing::error!(error_kind = crate::error_kind(&e), "load cbl list failed"); ApiError::Internal("Internal Server Error".to_string()) })?
        .ok_or_else(|| ApiError::NotFound(format!("CBL source list {list_id} not found or not active")))?;
    Ok(CblListMeta {
        id: row.get(0),
        source_repository: row.get(1),
        source_path: row.get(2),
        content_hash: row.get(3),
        revision_sha: row.get(4),
        name: row.get(5),
        declared_issue_count: row.get(6),
    })
}

#[instrument(skip(state, auth, request))]
pub async fn cbl_adoption_plan(
    State(state): State<Arc<AppState>>,
    auth: AuthenticatedUser,
    Path(list_id): Path<i32>,
    Json(request): Json<CblAdoptionPlanRequest>,
) -> Result<Json<CblAdoptionPreviewResponse>, IdentityError> {
    adoption_preview_for(
        &state,
        auth.id(),
        list_id,
        &request.series_decisions,
        &request.entry_decisions,
    )
    .await
    .map(Json)
}

/// Shared read-only reconcile + adoption-plan calculation. Used by
/// `POST .../adoption-plan` (explicit decisions) and
/// `GET .../adoption-preview` (no decisions, Python `preview_cbl_adoption`).
pub(crate) async fn adoption_preview_for(
    state: &Arc<AppState>,
    user_id: i32,
    list_id: i32,
    series_decisions: &HashMap<String, bool>,
    entry_decisions: &HashMap<String, bool>,
) -> Result<CblAdoptionPreviewResponse, IdentityError> {
    let pool = checkout(state).await?;
    let list_meta = load_active_cbl_list_meta(&pool, list_id).await?;
    let report_entries = reconcile_entries_for_adoption(&pool, user_id, &list_meta).await?;
    let planned =
        calculate_adoption_plan_entries(&report_entries, series_decisions, entry_decisions);
    Ok(build_adoption_preview_response(&list_meta, &planned))
}

pub(super) fn build_adoption_preview_response(
    list_meta: &CblListMeta,
    planned: &[serde_json::Map<String, JsonValue>],
) -> CblAdoptionPreviewResponse {
    let mut reused = 0i32;
    let mut missing = 0i32;
    let mut excluded = 0i32;
    let mut unresolved = 0i32;
    let mut awaiting = 0i32;
    let mut final_adopted_order = Vec::new();
    let mut reused_positions = Vec::new();
    let mut missing_positions = Vec::new();
    let mut excluded_positions = Vec::new();
    let mut unresolved_positions = Vec::new();
    let mut awaiting_positions = Vec::new();
    let mut entries = Vec::new();
    for e in planned {
        let pos = e.get("cbl_position").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let decision = e
            .get("adoption_decision")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        match decision.as_str() {
            "included_existing" => {
                reused += 1;
                final_adopted_order.push(pos);
                reused_positions.push(pos);
            }
            "would_create_missing" => {
                missing += 1;
                final_adopted_order.push(pos);
                missing_positions.push(pos);
            }
            "excluded" => {
                excluded += 1;
                excluded_positions.push(pos);
            }
            "unresolved" => {
                unresolved += 1;
                unresolved_positions.push(pos);
            }
            "awaiting_opt_in" => {
                awaiting += 1;
                awaiting_positions.push(pos);
            }
            _ => {}
        }
        entries.push(map_entry_response(e));
    }
    CblAdoptionPreviewResponse {
        source: CblSourceFingerprintResponse {
            source_list_id: list_meta.id,
            source_repository: public_cbl_repository(&list_meta.source_repository),
            source_path: list_meta.source_path.clone(),
            content_hash: list_meta.content_hash.clone(),
            revision_sha: list_meta.revision_sha.clone(),
        },
        total_positions: planned.len() as i32,
        entries,
        summary: CblAdoptionSummaryResponse {
            reused_existing_count: reused,
            missing_would_create_count: missing,
            excluded_count: excluded,
            unresolved_count: unresolved,
            awaiting_opt_in_count: awaiting,
            final_adopted_count: final_adopted_order.len() as i32,
            final_adopted_order,
            reused_existing_positions: reused_positions,
            missing_would_create_positions: missing_positions,
            excluded_positions,
            unresolved_positions,
            awaiting_opt_in_positions: awaiting_positions,
        },
    }
}

pub(super) fn j_i32(m: &serde_json::Map<String, JsonValue>, k: &str) -> i32 {
    m.get(k).and_then(|v| v.as_i64()).unwrap_or(0) as i32
}
pub(super) fn j_opt_i32(m: &serde_json::Map<String, JsonValue>, k: &str) -> Option<i32> {
    m.get(k).and_then(|v| {
        if v.is_null() {
            None
        } else {
            v.as_i64().map(|x| x as i32)
        }
    })
}
pub(super) fn j_str(m: &serde_json::Map<String, JsonValue>, k: &str) -> String {
    m.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
}
pub(super) fn j_opt_str(m: &serde_json::Map<String, JsonValue>, k: &str) -> Option<String> {
    m.get(k).and_then(|v| {
        if v.is_null() {
            None
        } else {
            v.as_str().map(|s| s.to_string())
        }
    })
}
pub(super) fn j_bool(m: &serde_json::Map<String, JsonValue>, k: &str) -> bool {
    m.get(k).and_then(|v| v.as_bool()).unwrap_or(false)
}

pub(super) fn map_entry_response(e: &serde_json::Map<String, JsonValue>) -> CblAdoptionEntryResponse {
    let exclusion_ids = e
        .get("collection_exclusion_ids")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_i64().map(|n| n as i32))
                .collect()
        })
        .unwrap_or_default();
    CblAdoptionEntryResponse {
        collection_excluded: j_bool(e, "collection_excluded"),
        collection_exclusion_reason: j_opt_str(e, "collection_exclusion_reason"),
        collection_exclusion_ids: exclusion_ids,
        cbl_position: j_i32(e, "cbl_position"),
        cbl_entry_id: j_i32(e, "cbl_entry_id"),
        series_name: j_str(e, "series_name"),
        issue_number: j_str(e, "issue_number"),
        series_group_id: j_str(e, "series_group_id"),
        volume_year: j_opt_i32(e, "volume_year"),
        publication_year: j_opt_i32(e, "publication_year"),
        adoption_class: j_str(e, "adoption_class"),
        adoption_decision: j_str(e, "adoption_decision"),
        adopted: j_bool(e, "adopted"),
        comicvine_issue_id: j_opt_str(e, "comicvine_issue_id"),
        comicvine_series_id: j_opt_str(e, "comicvine_series_id"),
        series_provider: j_opt_str(e, "series_provider"),
        series_external_id: j_opt_str(e, "series_external_id"),
        resolved_issue_id: j_opt_i32(e, "resolved_issue_id"),
        canonical_issue_id: j_opt_i32(e, "canonical_issue_id"),
        read_status: j_opt_str(e, "read_status"),
        read_at: j_opt_str(e, "read_at"),
        resolution_status: j_str(e, "resolution_status"),
        is_duplicate_identity: j_bool(e, "is_duplicate_identity"),
    }
}

pub(super) fn normalize_volume(provider: &str, external_id: &str) -> (String, String) {
    let provider = provider.trim().to_ascii_lowercase();
    let value = external_id.trim().to_string();
    if provider == "comicvine" {
        let digits = value.strip_prefix("4050-").unwrap_or(&value);
        if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = digits.parse::<i64>() {
                return (provider, n.to_string());
            }
        }
    }
    (provider, value)
}
