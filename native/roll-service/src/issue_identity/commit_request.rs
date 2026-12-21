use super::*;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CommitSeriesDecision {
    pub series_name: String,
    pub decision: String,
}
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CommitEntryOverride {
    pub cbl_position: i32,
    pub decision: String,
}
#[derive(Debug, Deserialize, utoipa::ToSchema)]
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
    match do_cbl_adoption_commit(&state, auth, list_id, request).await {
        Ok((status, resp)) => Ok((status, Json(resp))),
        Err(e) => Err(map_commit_error(e)),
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

pub(super) async fn replay_cbl_adoption_receipt(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    list_id: i32,
    fingerprint: &str,
) -> Result<Option<CblAdoptionCommitResponseWire>, CommitErr> {
    // Rebuild the replayed response from the typed receipt rows plus the live
    // canonical list (#7648). The receipt's JSON column is still dual-written
    // but is no longer read here.
    let row = tx
        .run_query_opt(
            "SELECT r.id, r.request_fingerprint, r.custom_cbl_list_id,
                    sl.custom_cbl_list_id, sl.list_version, sl.selections_json,
                    l.name
             FROM cbl_adoption_receipts r
             LEFT JOIN custom_cbl_source_links sl
               ON sl.user_id = r.user_id
              AND sl.cbl_source_list_id = r.cbl_source_list_id
             LEFT JOIN custom_cbl_lists l
               ON l.id = sl.custom_cbl_list_id AND l.user_id = sl.user_id
             WHERE r.user_id = $1 AND r.cbl_source_list_id = $2",
            &[&user_id, &list_id],
        )
        .await
        .map_err(|e| {
            if crate::db::is_transport_failure(&e) {
                CommitErr::Db(ApiError::database_unavailable())
            } else {
                CommitErr::Unexpected(format!("lookup adoption receipt: {e}"))
            }
        })?;
    let Some(row) = row else { return Ok(None) };
    let stored_fingerprint: String = row.get(1);
    if stored_fingerprint != fingerprint {
        return Ok(None);
    }
    let receipt_id: i32 = row.get(0);
    let receipt_list_id: Option<i32> = row.get(2);
    let link_list_id: Option<i32> = row.get(3);
    // Legacy receipts predate the canonical-list column; the owner-scoped
    // source link is the durable identity for them.
    let Some(custom_cbl_list_id) = receipt_list_id.or(link_list_id) else {
        return Ok(None);
    };
    let list_version: i32 = row.get::<_, Option<i32>>(4).unwrap_or(0);
    let selections: Option<JsonValue> = row.get(5);
    // Without the live list there is no name or version to report, and a
    // receipt is deleted with its list, so this is only a torn legacy row.
    let Some(name) = row.get::<_, Option<String>>(6) else {
        return Ok(None);
    };

    let mut created_positions = Vec::new();
    let mut reused_positions = Vec::new();
    let mut unresolved_positions = Vec::new();
    let mut excluded_positions = Vec::new();
    for position in tx
        .run_query(
            "SELECT outcome, position FROM cbl_adoption_receipt_positions
             WHERE receipt_id = $1 ORDER BY outcome, ordinal",
            &[&receipt_id],
        )
        .await
        .map_err(|e| {
            if crate::db::is_transport_failure(&e) {
                CommitErr::Db(ApiError::database_unavailable())
            } else {
                CommitErr::Unexpected(format!("lookup adoption receipt positions: {e}"))
            }
        })?
    {
        let outcome: String = position.get(0);
        let value: i32 = position.get(1);
        match outcome.as_str() {
            "created" => created_positions.push(value),
            "reused" => reused_positions.push(value),
            "unresolved" => unresolved_positions.push(value),
            "excluded" => excluded_positions.push(value),
            _ => {
                return Err(CommitErr::Unexpected(format!(
                    "unknown adoption receipt position outcome: {outcome}"
                )))
            }
        }
    }

    let overlap_decisions: Vec<JsonValue> = tx
        .run_query(
            "SELECT overlap_id, choice FROM cbl_adoption_receipt_overlap_decisions
             WHERE receipt_id = $1 ORDER BY ordinal",
            &[&receipt_id],
        )
        .await
        .map_err(|e| {
            if crate::db::is_transport_failure(&e) {
                CommitErr::Db(ApiError::database_unavailable())
            } else {
                CommitErr::Unexpected(format!("lookup adoption receipt overlap decisions: {e}"))
            }
        })?
        .into_iter()
        .map(|decision| {
            serde_json::json!({
                "overlap_id": decision.get::<_, String>(0),
                "choice": decision.get::<_, String>(1),
            })
        })
        .collect();

    // #7650: a legacy receipt may predate the stored selections document. The
    // typed source-link decisions are the durable copy, so recover from them
    // instead of replaying a null document.
    let selections = match selections {
        Some(selections) => Some(selections),
        None => {
            let link = tx
                .run_query_opt(
                    concat!(
                        "SELECT ",
                        include_str!("../source_link_selections_text.sql"),
                        "
             FROM custom_cbl_source_links sl
             WHERE sl.user_id = $1 AND sl.cbl_source_list_id = $2"
                    ),
                    &[&user_id, &list_id],
                )
                .await
                .map_err(|e| {
                    if crate::db::is_transport_failure(&e) {
                        CommitErr::Db(ApiError::database_unavailable())
                    } else {
                        CommitErr::Unexpected(format!("lookup replay source link: {e}"))
                    }
                })?;
            link.and_then(|link| parse_json_text(link.get(0)))
        }
    };

    Ok(Some(CblAdoptionCommitResponseWire {
        custom_cbl_list_id,
        list_version,
        name,
        reused_positions,
        created_positions,
        excluded_positions,
        unresolved_positions,
        selections,
        overlap_decisions: Some(JsonValue::Array(overlap_decisions)),
    }))
}

fn receipt_write_error(context: &'static str) -> impl Fn(tokio_postgres::Error) -> CommitErr {
    move |e| {
        if crate::db::is_transport_failure(&e) {
            CommitErr::Db(ApiError::database_unavailable())
        } else {
            CommitErr::Unexpected(format!("{context}: {e}"))
        }
    }
}

pub(super) async fn store_cbl_adoption_receipt(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    list_id: i32,
    custom_cbl_list_id: i32,
    fingerprint: &str,
    response: &CblAdoptionCommitResponseWire,
) -> Result<(), CommitErr> {
    let response_json =
        serde_json::to_value(response).map_err(|e| CommitErr::Unexpected(e.to_string()))?;
    // Dual write (#7648): the JSON column stays the rollback copy until the
    // drop issue, and the typed rows are written from the same in-memory
    // response in the same transaction. The receipt is upserted per
    // (reader, source list), so its child rows are replaced with it.
    let receipt_id: i32 = tx
        .run_query_one(
            "INSERT INTO cbl_adoption_receipts (user_id, cbl_source_list_id, custom_cbl_list_id, request_fingerprint, created_at, response_json)
             VALUES ($1,$2,$3,$4,NOW(),$5)
             ON CONFLICT (user_id, cbl_source_list_id)
             DO UPDATE SET custom_cbl_list_id = EXCLUDED.custom_cbl_list_id, request_fingerprint = EXCLUDED.request_fingerprint, response_json = EXCLUDED.response_json, created_at = NOW()
             RETURNING id",
            &[&user_id, &list_id, &custom_cbl_list_id, &fingerprint, &response_json],
        )
        .await
        .map_err(receipt_write_error("store adoption receipt"))?
        .get(0);
    tx.run_execute(
        "DELETE FROM cbl_adoption_receipt_positions WHERE receipt_id = $1",
        &[&receipt_id],
    )
    .await
    .map_err(receipt_write_error("replace adoption receipt positions"))?;
    tx.run_execute(
        "DELETE FROM cbl_adoption_receipt_overlap_decisions WHERE receipt_id = $1",
        &[&receipt_id],
    )
    .await
    .map_err(receipt_write_error(
        "replace adoption receipt overlap decisions",
    ))?;
    tx.run_execute(
        "INSERT INTO cbl_adoption_receipt_positions (receipt_id, outcome, ordinal, position)
         SELECT $1, lists.outcome, (element.ordinality - 1)::integer,
                (element.value #>> '{}')::integer
         FROM (VALUES
             ('created', $2::jsonb -> 'created_positions'),
             ('reused', $2::jsonb -> 'reused_positions'),
             ('unresolved', $2::jsonb -> 'unresolved_positions'),
             ('excluded', $2::jsonb -> 'excluded_positions')
         ) AS lists(outcome, payload)
         CROSS JOIN LATERAL jsonb_array_elements(
             CASE WHEN jsonb_typeof(lists.payload) = 'array'
                  THEN lists.payload ELSE '[]'::jsonb END
         ) WITH ORDINALITY AS element(value, ordinality)",
        &[&receipt_id, &response_json],
    )
    .await
    .map_err(receipt_write_error("store adoption receipt positions"))?;
    tx.run_execute(
        "INSERT INTO cbl_adoption_receipt_overlap_decisions (receipt_id, ordinal, overlap_id, choice)
         SELECT $1, (element.ordinality - 1)::integer,
                element.value ->> 'overlap_id',
                element.value ->> 'choice'
         FROM jsonb_array_elements(
             CASE WHEN jsonb_typeof($2::jsonb -> 'overlap_decisions') = 'array'
                  THEN $2::jsonb -> 'overlap_decisions' ELSE '[]'::jsonb END
         ) WITH ORDINALITY AS element(value, ordinality)
         WHERE jsonb_typeof(element.value) = 'object'
           AND jsonb_typeof(element.value -> 'overlap_id') = 'string'
           AND jsonb_typeof(element.value -> 'choice') = 'string'",
        &[&receipt_id, &response_json],
    )
    .await
    .map_err(receipt_write_error("store adoption receipt overlap decisions"))?;
    Ok(())
}
