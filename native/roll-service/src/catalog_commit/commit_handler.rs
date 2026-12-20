//! The `POST /api/v2/series-mapping-commits` handler. Split out of
//! `catalog_commit.rs` (#7428).

use super::*;

/// Commit an approved series-mapping preview.
///
/// A repeated idempotency key replays the stored result.
#[utoipa::path(
    post,
    path = "/api/v2/series-mapping-commits",
    operation_id = "commit_series_mapping",
    request_body = CommitRequest,
    responses(
        (status = 200, description = "Commit result", body = CommitResponse),
        (status = 401, description = "Authentication required"),
        (status = 409, description = "preview_stale, preview_expired, confirmed_mapping_conflict, no_applicable_rows, idempotency_conflict, or a projected reading graph cycle"),
        (status = 422, description = "invalid_approved_row"),
    ),
    tag = "catalog",
    security(("HTTPBearer" = []))
)]
pub async fn commit_series_mapping_handler(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    AxumJson(req): AxumJson<CommitRequest>,
) -> Result<Json<CommitResponse>, ApiError> {
    let started = Instant::now();
    let normalized_key = req.idempotency_key.trim().to_string();
    if normalized_key.is_empty() {
        return Err(conflict(ERROR_IDEMPOTENCY_CONFLICT));
    }
    let canonical_rows = canonical_row_ids(&req.approved_row_ids);
    if req
        .approved_row_ids
        .iter()
        .filter(|id| !id.trim().is_empty())
        .count()
        != canonical_rows.len()
    {
        return Err(unprocessable(ERROR_INVALID_APPROVED_ROW));
    }
    let fingerprint = request_fingerprint(&req.preview_token, &canonical_rows);

    let payload = verify_preview_token(&state.preview_token_secret, &req.preview_token, user.id())?;

    let conn = db::checkout(&state).await?;

    // Idempotency resolved before revalidation
    if let Some(replay) = replay_receipt(&conn, user.id(), &normalized_key, &fingerprint).await? {
        return Ok(Json(replay));
    }

    let provider = payload
        .get("provider")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let series_external_id = payload
        .get("provider_series_external_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let scope_mode = payload
        .get("scope_mode")
        .and_then(|v| v.as_str())
        .unwrap_or(SCOPE_MODE_CONFIRMED_ORIGIN)
        .to_string();
    let origin_issue_id = payload
        .get("origin_issue_id")
        .and_then(|v| v.as_i64())
        .and_then(|v| i32::try_from(v).ok());
    let Some(origin_issue_id) = origin_issue_id else {
        return Err(conflict(ERROR_PREVIEW_STALE));
    };
    if provider.is_empty() || series_external_id.is_empty() {
        return Err(conflict(ERROR_PREVIEW_STALE));
    }

    let token_scope_key = payload
        .get("scope_key")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let token_digest = payload
        .get("classification_digest")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    // Rebuild plan from current DB state. Legacy tokens keep the whole-plan
    // digest gate; row-level tokens only keep the signed provider scope.
    let plan = build_plan_for_commit(
        &state.comicvine_limits,
        &state.outbound,
        &conn,
        user.id(),
        origin_issue_id,
        &provider,
        &series_external_id,
        &scope_mode,
    )
    .await?;

    let scope_status = plan_scope_status(&plan);
    let signed = approval_validation::signed_row_identities(&payload);
    // Row-level tokens are bound to the selected provider volume by their
    // signature and by the rows resolved from the rebuilt plan. A scope key
    // can legitimately move when an unapproved or selected row changes, so it
    // must not invalidate the remaining approvals.
    let provider_scope_ok = if signed.is_some() {
        plan.get("provider_series")
            .and_then(|series| series.get("id"))
            .and_then(Value::as_str)
            .map(|id| id == series_external_id)
            .unwrap_or(true)
    } else {
        plan.get("scope_key").and_then(|v| v.as_str()).unwrap_or("") == token_scope_key
            && plan
                .get("state_digest")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                == token_digest
    };
    if scope_status != "available" || !provider_scope_ok {
        // concurrent identical commit may have won
        if let Some(replay) =
            replay_receipt(&conn, user.id(), &normalized_key, &fingerprint).await?
        {
            return Ok(Json(replay));
        }
        return Err(conflict(ERROR_PREVIEW_STALE));
    }

    let plan_rows = plan_rows_vec(&plan);
    let approvable = approval_validation::signed_approvable_rows(&payload);
    let correlation_id = sha256_hex(&normalized_key);
    let correlation_id = &correlation_id[..16];
    let outcome = approval_validation::validate_approved_rows(
        &conn,
        user.id(),
        &canonical_rows,
        &plan_rows,
        signed.as_ref(),
        approvable.as_ref(),
        &provider,
        correlation_id,
    )
    .await?;
    approval_validation::log_refused_rows(&outcome.refused);
    if outcome.applicable.is_empty() {
        if let Some(replay) =
            replay_receipt(&conn, user.id(), &normalized_key, &fingerprint).await?
        {
            return Ok(Json(replay));
        }
        return Err(conflict(ERROR_NO_APPLICABLE_ROWS));
    }

    // Fill whatever art the provider can return for approved rows that have
    // none, in bounded chunks, before the durable write. A missing cover never
    // removes a row from the commit. The hydration runs under the shared
    // inline budget so a slow or absent provider can never push the durable
    // write past the request deadline (#6346): the budget caps the wait at
    // 3s and the rows fall back to the exact-issue retry path. Release the
    // pooled connection while the provider request runs so a small pool is
    // not starved by network latency.
    let mut applicable = outcome.applicable;
    drop(conn);
    hydrate_approved_covers(
        &state.comicvine_limits,
        &state.outbound,
        &mut applicable,
        inline_hydration_budget(started.elapsed()),
    )
    .await;
    let mut conn = db::checkout(&state).await?;

    let response = persist_commit_or_replay(
        &mut conn,
        user.id(),
        &applicable,
        &provider,
        &series_external_id,
        &normalized_key,
        &fingerprint,
        &plan_rows,
        plan.get("provider_series"),
        &outcome.refused,
        correlation_id,
    )
    .await?;
    // A series-mapping commit persists the confirmed roster identities only.
    // Its single provider pass above is the bounded cover-only batch (never
    // one request per imported issue, never deep metadata): deep metadata is
    // still fetched later by the exact-issue open or explicit Retry path
    // (#5922). The commit is durable and the connection is dropped as soon as
    // persistence finishes.
    drop(conn);

    Ok(Json(response))
}
