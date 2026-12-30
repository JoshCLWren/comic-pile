use super::*;

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct CommitSeriesDecision {
    pub series_name: String,
    pub decision: String,
}
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct CommitEntryOverride {
    pub cbl_position: i32,
    pub decision: String,
}
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct CblAdoptionCommitRequest {
    #[serde(default)]
    pub entry_decisions: std::collections::HashMap<i32, String>,
    #[serde(default)]
    pub series_decisions: Vec<CommitSeriesDecision>,
    #[serde(default)]
    pub series_overrides: Vec<CommitEntryOverride>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
    pub content_hash: String,
    pub revision_sha: String,
    /// Expected version of the owner-scoped canonical Reading List. When the
    /// source has already been adopted, a mismatch fails the whole commit with
    /// 409 before any row is written, so a stale preview cannot overwrite a
    /// list the reader edited after the preview was produced.
    #[serde(default)]
    pub list_version: Option<i32>,
    /// Overlap decisions the reader approved for this commit. Persisted with
    /// the selections so a reopened list restores them instead of silently
    /// dropping the reader's choices.
    #[serde(default)]
    pub overlap_decisions: Option<JsonValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CblAdoptionCommitResponseWire {
    /// Stable ID of the canonical owner-scoped `custom_cbl_lists` row. This is
    /// the identity a caller must use to reopen or update the adopted list.
    #[serde(default)]
    pub custom_cbl_list_id: i32,
    /// Version of the canonical list after this commit. Pass it back as
    /// `list_version` to guard a later commit against a stale list.
    #[serde(default)]
    pub list_version: i32,
    /// Display name of the canonical list. Names are not identity: two owned
    /// lists may share one, so callers address the list by its ID.
    #[serde(default)]
    pub name: String,
    pub reused_positions: Vec<i32>,
    pub created_positions: Vec<i32>,
    pub excluded_positions: Vec<i32>,
    pub unresolved_positions: Vec<i32>,
    /// Committed checkbox decisions, restored on reopen.
    #[serde(default)]
    pub selections: Option<JsonValue>,
    /// Committed overlap decisions, restored on reopen.
    #[serde(default)]
    pub overlap_decisions: Option<JsonValue>,
}

pub(super) fn adoption_conflict(code: &str, message: &str) -> (StatusCode, Json<JsonValue>) {
    (
        StatusCode::CONFLICT,
        Json(serde_json::json!({"detail": {"code": code, "message": message}})),
    )
}
pub(super) fn adoption_422(message: &str) -> (StatusCode, Json<JsonValue>) {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(serde_json::json!({"detail": {"code": "adoption_error", "message": message}})),
    )
}
pub(super) fn adoption_unexpected() -> (StatusCode, Json<JsonValue>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(
            serde_json::json!({"detail": {"code": "adoption_unexpected_error", "message": "Adoption failed unexpectedly. Check your Reading Lists before trying again."}}),
        ),
    )
}

#[instrument(skip(state, auth, request))]
pub async fn cbl_adoption_commit(
    State(state): State<Arc<AppState>>,
    auth: AuthenticatedUser,
    Path(list_id): Path<i32>,
    Json(request): Json<CblAdoptionCommitRequest>,
) -> Result<(StatusCode, Json<CblAdoptionCommitResponseWire>), (StatusCode, Json<JsonValue>)> {
    if let Some(err) = validate_commit_request(&request) {
        return Err(err);
    }
    const DEADLOCK_ATTEMPTS: u32 = 3;
    const DEADLOCK_BASE_DELAY_MS: u64 = 25;
    let mut attempt = 0u32;
    loop {
        match do_cbl_adoption_commit(&state, auth, list_id, request.clone()).await {
            Ok((status, resp)) => return Ok((status, Json(resp))),
            Err(CommitErr::Db(ApiError::DeadlockDetected)) if attempt + 1 < DEADLOCK_ATTEMPTS => {
                tokio::time::sleep(std::time::Duration::from_millis(
                    DEADLOCK_BASE_DELAY_MS.saturating_mul(1u64 << attempt.min(16)),
                ))
                .await;
                attempt += 1;
            }
            Err(e) => return Err(map_commit_error(e)),
        }
    }
}

pub(super) enum CommitErr {
    Stale(String),
    Adoption(String),
    /// The reader already owns this source (#6634). A second "add" must stop
    /// instead of silently reusing or re-pointing the existing list.
    AlreadyAdopted(String),
    GraphCycle(String),
    #[allow(dead_code)]
    NotFound(String),
    #[allow(dead_code)]
    Unexpected(String),
    Db(ApiError),
}

pub(super) fn validate_commit_request(
    request: &CblAdoptionCommitRequest,
) -> Option<(StatusCode, Json<JsonValue>)> {
    let mut errors = Vec::new();
    for (key, value) in &request.entry_decisions {
        if value != "include" && value != "exclude" {
            errors.push(ValidationErrorItem {
                error_type: "enum".to_string(),
                loc: vec![
                    "body".to_string(),
                    "entry_decisions".to_string(),
                    key.to_string(),
                ],
                msg: "Input should be 'include' or 'exclude'".to_string(),
                input: JsonValue::String(value.clone()),
                ctx: Some(serde_json::json!({"expected": "'include' or 'exclude'"})),
            });
        }
    }
    for (index, item) in request.series_decisions.iter().enumerate() {
        if item.decision != "include" && item.decision != "exclude" {
            errors.push(ValidationErrorItem {
                error_type: "enum".to_string(),
                loc: vec![
                    "body".to_string(),
                    "series_decisions".to_string(),
                    index.to_string(),
                    "decision".to_string(),
                ],
                msg: "Input should be 'include' or 'exclude'".to_string(),
                input: JsonValue::String(item.decision.clone()),
                ctx: Some(serde_json::json!({"expected": "'include' or 'exclude'"})),
            });
        }
    }
    for (index, item) in request.series_overrides.iter().enumerate() {
        if item.decision != "include" && item.decision != "exclude" {
            errors.push(ValidationErrorItem {
                error_type: "enum".to_string(),
                loc: vec![
                    "body".to_string(),
                    "series_overrides".to_string(),
                    index.to_string(),
                    "decision".to_string(),
                ],
                msg: "Input should be 'include' or 'exclude'".to_string(),
                input: JsonValue::String(item.decision.clone()),
                ctx: Some(serde_json::json!({"expected": "'include' or 'exclude'"})),
            });
        }
    }
    if errors.is_empty() {
        None
    } else {
        Some((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({"detail": errors})),
        ))
    }
}

// Only COMMIT needs this distinction: without a server rejection, the write
// may already be durable. SQLSTATE 40003 means statement completion unknown.
// Return the existing retryable response so the reader replays the frozen
// request, not a second adoption. Keep confirmed server rejections separate.
pub(super) fn adoption_commit_failure(sqlstate: Option<&str>) -> CommitErr {
    if sqlstate == Some("40P01") {
        return CommitErr::Db(ApiError::DeadlockDetected);
    }
    if matches!(sqlstate, None | Some("40003"))
        || crate::db::failure_status(sqlstate, false) == StatusCode::SERVICE_UNAVAILABLE
    {
        CommitErr::Db(ApiError::database_unavailable())
    } else {
        CommitErr::Unexpected("adoption commit rejected".into())
    }
}

pub(super) fn map_commit_error(e: CommitErr) -> (StatusCode, Json<JsonValue>) {
    match e {
        CommitErr::Stale(msg) => adoption_conflict("stale_preview", &msg),
        CommitErr::Adoption(msg) => adoption_422(&msg),
        CommitErr::AlreadyAdopted(msg) => adoption_conflict("already_adopted", &msg),
        CommitErr::NotFound(msg) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"detail": msg})),
        ),
        CommitErr::Unexpected(_) => adoption_unexpected(),
        CommitErr::GraphCycle(message) => adoption_conflict("reading_constraint_cycle", &message),
        CommitErr::Db(api) if api.is_deadlock() => {
            let status = api.status();
            (status, Json(serde_json::json!({"detail": api.detail()})))
        }
        CommitErr::Db(api) => {
            if api.is_database_unavailable() {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(
                        serde_json::json!({"error":{"code":"database_unavailable","message":"Database is temporarily unavailable.","status":"unavailable"}}),
                    ),
                )
            } else {
                adoption_unexpected()
            }
        }
    }
}

pub(super) fn normalize_decisions(
    req: &CblAdoptionCommitRequest,
) -> (
    std::collections::HashMap<i32, String>,
    std::collections::HashMap<String, String>,
    std::collections::HashMap<i32, String>,
) {
    let mut series = std::collections::HashMap::new();
    for s in &req.series_decisions {
        series.insert(s.series_name.clone(), s.decision.clone());
    }
    let mut overrides = std::collections::HashMap::new();
    for o in &req.series_overrides {
        overrides.insert(o.cbl_position, o.decision.clone());
    }
    (req.entry_decisions.clone(), series, overrides)
}

pub(super) fn tx_db_error(error: tokio_postgres::Error, context: &str) -> ApiError {
    if crate::db::is_transport_failure(&error) {
        ApiError::database_unavailable()
    } else if context.is_empty() {
        ApiError::Internal(error.to_string())
    } else {
        ApiError::Internal(format!("{context}: {error}"))
    }
}

pub(super) fn cbl_adoption_request_fingerprint(list_id: i32, request: &CblAdoptionCommitRequest) -> String {
    let mut entry_decisions: Vec<(i32, &str)> = request
        .entry_decisions
        .iter()
        .map(|(k, v)| (*k, v.as_str()))
        .collect();
    entry_decisions.sort_by_key(|(k, _)| *k);
    let mut series_decisions: Vec<(&str, &str)> = request
        .series_decisions
        .iter()
        .map(|s| (s.series_name.as_str(), s.decision.as_str()))
        .collect();
    series_decisions.sort_by(|a, b| a.0.cmp(b.0).then(a.1.cmp(b.1)));
    let mut series_overrides: Vec<(i32, &str)> = request
        .series_overrides
        .iter()
        .map(|s| (s.cbl_position, s.decision.as_str()))
        .collect();
    series_overrides.sort_by_key(|(k, _)| *k);
    let payload = serde_json::json!({
        "list_id": list_id,
        "content_hash": request.content_hash,
        "revision_sha": request.revision_sha,
        "entry_decisions": entry_decisions,
        "series_decisions": series_decisions,
        "series_overrides": series_overrides,
        "idempotency_key": request.idempotency_key.as_deref(),
        // A version guard or a newly approved overlap decision is part of the
        // committed intent: replaying an older receipt would skip both.
        "list_version": request.list_version,
        "overlap_decisions": request.overlap_decisions,
    });
    let serialized = serde_json::to_vec(&payload).unwrap_or_default();
    sha256_hex(&serialized)
}
