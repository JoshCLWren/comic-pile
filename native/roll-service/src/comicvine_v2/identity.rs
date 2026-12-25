//! Identity and metadata correction handlers. Split from `comicvine_v2.rs` (#7428).

use super::*;

/// `GET /api/v2/comicvine/issues/{issue_id}/identity`.
#[utoipa::path(
    get,
    path = "/api/v2/comicvine/issues/{issue_id}/identity",
    params(("issue_id" = i32, Path, description = "ComicPile issue ID")),
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Owned identity state", body = IssueIdentityResponse),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 404, description = "Issue not owned"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_issue_identity(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    issue_id: Result<Path<String>, PathRejection>,
) -> Result<Json<IssueIdentityResponse>, ApiError> {
    let issue_id = path_int(issue_id)?;
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    let response = identity_state(&tx, user.id(), issue_id).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(response))
}

/// `GET /api/v2/comicvine/issues/{issue_id}/metadata:corrections`.
#[utoipa::path(
    get,
    path = "/api/v2/comicvine/issues/{issue_id}/metadata:corrections",
    params(("issue_id" = i32, Path, description = "ComicPile issue ID")),
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Active corrections", body = MetadataCorrectionsResponse),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 404, description = "Issue not owned"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn list_corrections(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    issue_id: Result<Path<String>, PathRejection>,
) -> Result<Json<MetadataCorrectionsResponse>, ApiError> {
    let issue_id = path_int(issue_id)?;
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    let response = corrections_list(&tx, user.id(), issue_id).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(response))
}

/// `POST /api/v2/comicvine/issues/{issue_id}/identity:confirm` (Python
/// `save_confirmed_comicvine_identity`).
#[utoipa::path(
    post,
    path = "/api/v2/comicvine/issues/{issue_id}/identity:confirm",
    params(("issue_id" = i32, Path, description = "ComicPile issue ID")),
    request_body = ConfirmIdentityRequest,
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Confirmed identity state", body = IssueIdentityResponse),
        (status = 400, description = "Identity or correction conflict"),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 403, description = "CSRF validation failed"),
        (status = 404, description = "Issue not owned"),
        (status = 409, description = "Identity change would introduce a reading cycle; nothing changed"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn confirm_identity(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    issue_id: Result<Path<String>, PathRejection>,
    request: Result<Json<ConfirmIdentityRequest>, JsonRejection>,
) -> Result<Json<IssueIdentityResponse>, ApiError> {
    let started = Instant::now();
    let issue_id = path_int(issue_id)?;
    let Json(request) = request.map_err(|_| validation_failed())?;
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    crate::queue::lock_queue(&tx, user.id()).await?;
    lock_owned_issue(&tx, user.id(), issue_id).await?;
    let before = crate::reading_graph::write_guard::before_issue_identity_change(&tx, user).await?;
    let expected = crate::comicvine_corrections::confirm_issue_identity(
        &tx,
        user.id(),
        issue_id,
        request.comicvine_issue_id,
        "user_confirmed",
    )
    .await?;
    let mut response = identity_state(&tx, user.id(), issue_id).await?;
    crate::reading_graph::write_guard::validate_transition(&tx, user, before).await?;
    tx.commit().await.map_err(db::query_error)?;
    // Release the pooled connection before inline hydration checks one out;
    // on a small pool the handler holding it would starve the hydrator.
    drop(connection);
    response.metadata_hydration = hydrate_confirmed_identity_if_configured(
        &state,
        user.id(),
        issue_id,
        Some(&expected),
        started,
        false,
    )
    .await;
    Ok(Json(response))
}

/// Best-effort synchronous creator-credit hydration after a confirmed mapping
/// commits. Shared metadata persistence guards all affected reader graphs.
/// On failure the metadata is preserved and the user can retry explicitly.
///
/// Returns `None` when no credential is configured: no attempt was made, so
/// the response must omit its hydration field and keep the frozen wire shape.
/// `expected_external_id` is the identity the caller's response describes; a
/// remap before hydration's first lookup is rejected as `not_confirmed`.
pub(super) async fn hydrate_confirmed_identity_if_configured(
    state: &AppState,
    user_id: i32,
    issue_id: i32,
    expected_external_id: Option<&str>,
    started: Instant,
    force: bool,
) -> Option<MetadataHydration> {
    let api_key = crate::comicvine_provider::provider_api_key()?;
    Some(
        hydrate_confirmed_identity_inline_for(
            state,
            user_id,
            issue_id,
            expected_external_id,
            // `force` is only the explicit metadata:refresh route, whose
            // whole job is fetching; saves keep the 3s inline cap (#8021).
            if force {
                explicit_refresh_budget(started.elapsed())
            } else {
                inline_hydration_budget(started.elapsed())
            },
            &api_key,
            force,
        )
        .await,
    )
}

/// `POST /api/v2/comicvine/issues/{issue_id}/identity:replace` (Python
/// `replace_comicvine_identity`): the issue row is locked before any mapping
/// changes; the old confirmed ComicVine mappings become `rejected`.
#[utoipa::path(
    post,
    path = "/api/v2/comicvine/issues/{issue_id}/identity:replace",
    params(("issue_id" = i32, Path, description = "ComicPile issue ID")),
    request_body = ReplaceIdentityRequest,
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Replaced identity state", body = IssueIdentityResponse),
        (status = 400, description = "Identity or correction conflict"),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 403, description = "CSRF validation failed"),
        (status = 404, description = "Issue not owned"),
        (status = 409, description = "Identity change would introduce a reading cycle; nothing changed"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn replace_identity(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    issue_id: Result<Path<String>, PathRejection>,
    request: Result<Json<ReplaceIdentityRequest>, JsonRejection>,
) -> Result<Json<IssueIdentityResponse>, ApiError> {
    let started = Instant::now();
    let issue_id = path_int(issue_id)?;
    let Json(request) = request.map_err(|_| validation_failed())?;
    if reason_too_long(request.reason.as_deref()) {
        return Err(unprocessable("reason is too long"));
    }
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    crate::queue::lock_queue(&tx, user.id()).await?;
    lock_owned_issue(&tx, user.id(), issue_id).await?;
    let before = crate::reading_graph::write_guard::before_issue_identity_change(&tx, user).await?;
    // Python `reason or "replaced by user"`.
    let reason = request
        .reason
        .filter(|reason| !reason.is_empty())
        .unwrap_or_else(|| "replaced by user".to_owned());
    let expected = crate::comicvine_corrections::replace_issue_identity(
        &tx,
        user.id(),
        issue_id,
        request.comicvine_issue_id,
        &reason,
    )
    .await?;
    let mut response = identity_state(&tx, user.id(), issue_id).await?;
    crate::reading_graph::write_guard::validate_transition(&tx, user, before).await?;
    tx.commit().await.map_err(db::query_error)?;
    drop(connection);
    response.metadata_hydration = hydrate_confirmed_identity_if_configured(
        &state,
        user.id(),
        issue_id,
        Some(&expected),
        started,
        false,
    )
    .await;
    Ok(Json(response))
}

/// `DELETE /api/v2/comicvine/issues/{issue_id}/identity` (Python
/// `remove_comicvine_identity`): the confirmed mapping becomes `unresolved`.
#[utoipa::path(
    delete,
    path = "/api/v2/comicvine/issues/{issue_id}/identity",
    params(("issue_id" = i32, Path, description = "ComicPile issue ID")),
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Identity removed", body = IssueIdentityResponse),
        (status = 400, description = "Identity or correction conflict"),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 403, description = "CSRF validation failed"),
        (status = 404, description = "Issue not owned"),
        (status = 409, description = "Identity change would introduce a reading cycle; nothing changed"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn remove_identity(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    issue_id: Result<Path<String>, PathRejection>,
) -> Result<Json<IssueIdentityResponse>, ApiError> {
    let issue_id = path_int(issue_id)?;
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    crate::queue::lock_queue(&tx, user.id()).await?;
    lock_owned_issue(&tx, user.id(), issue_id).await?;
    let before = crate::reading_graph::write_guard::before_issue_identity_change(&tx, user).await?;
    crate::comicvine_corrections::unlink_issue_identity(&tx, user.id(), issue_id).await?;
    let response = identity_state(&tx, user.id(), issue_id).await?;
    crate::reading_graph::write_guard::validate_transition(&tx, user, before).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(response))
}

/// `POST /api/v2/comicvine/issues/{issue_id}/metadata:correct` (Python
/// `apply_metadata_correction`). The provider value is Python
/// `str(metadata_json.get(field_name, "")) or None` over the issue's
/// confirmed identity metadata (#4636390879: `null` is `"None"`, booleans
/// `True`/`False`, objects and lists their Python repr).
#[utoipa::path(
    post,
    path = "/api/v2/comicvine/issues/{issue_id}/metadata:correct",
    params(("issue_id" = i32, Path, description = "ComicPile issue ID")),
    request_body = MetadataCorrectionRequest,
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Active corrections after the write", body = MetadataCorrectionsResponse),
        (status = 400, description = "Identity or correction conflict"),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 403, description = "CSRF validation failed"),
        (status = 404, description = "Issue not owned"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn apply_correction(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    issue_id: Result<Path<String>, PathRejection>,
    request: Result<Json<MetadataCorrectionRequest>, JsonRejection>,
) -> Result<Json<MetadataCorrectionsResponse>, ApiError> {
    let issue_id = path_int(issue_id)?;
    let Json(request) = request.map_err(|_| validation_failed())?;
    if reason_too_long(request.reason.as_deref()) {
        return Err(unprocessable("reason is too long"));
    }
    // `field_name` is a VARCHAR(100) column: Python surfaces an oversized
    // name as an unhandled 500 from the INSERT; Rust rejects it up front.
    if request.field_name.chars().count() > 100 {
        return Err(unprocessable("field_name is too long"));
    }
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    owned_issue(&tx, user.id(), issue_id).await?;
    // metadata-json-archive-read: arbitrary field correction requires raw provider payload
    let provider_value = tx
        .query_opt(
            "SELECT json_typeof(e.metadata_json) = 'object', (e.metadata_json -> $2)::text \
             FROM external_identities e \
             JOIN issue_external_identity_mappings m ON m.external_identity_id = e.id \
             WHERE m.issue_id = $1 AND m.status = 'confirmed' \
             LIMIT 1",
            &[&issue_id, &request.field_name],
        )
        .await
        .map_err(db::query_error)?
        .filter(|row| row.get::<_, Option<bool>>(0) == Some(true))
        .and_then(|row| row.get::<_, Option<String>>(1))
        .and_then(|text| crate::python_text::python_str_of_json(&text))
        .filter(|value| !value.is_empty());
    tx.execute(
        "INSERT INTO issue_metadata_corrections \
            (issue_id, field_name, provider_value, canonical_value, provenance, \
             created_by, reverted_at, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, 'user_correction', $5, NULL, now(), now())",
        &[
            &issue_id,
            &request.field_name,
            &provider_value,
            &request.canonical_value,
            &user.id(),
        ],
    )
    .await
    .map_err(db::query_error)?;
    let response = corrections_list(&tx, user.id(), issue_id).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(response))
}

/// `POST /api/v2/comicvine/issues/{issue_id}/metadata:revert` (Python
/// `revert_metadata_correction`: a soft delete).
#[utoipa::path(
    post,
    path = "/api/v2/comicvine/issues/{issue_id}/metadata:revert",
    params(("issue_id" = i32, Path, description = "ComicPile issue ID")),
    request_body = MetadataCorrectionRevertRequest,
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Active corrections after the revert", body = MetadataCorrectionsResponse),
        (status = 400, description = "Identity or correction conflict"),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 403, description = "CSRF validation failed"),
        (status = 404, description = "Issue not owned"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn revert_correction(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    issue_id: Result<Path<String>, PathRejection>,
    request: Result<Json<MetadataCorrectionRevertRequest>, JsonRejection>,
) -> Result<Json<MetadataCorrectionsResponse>, ApiError> {
    let issue_id = path_int(issue_id)?;
    let Json(request) = request.map_err(|_| validation_failed())?;
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    owned_issue(&tx, user.id(), issue_id).await?;
    let updated = tx
        .execute(
            "UPDATE issue_metadata_corrections c \
             SET reverted_at = now(), updated_at = now() \
             FROM issues i JOIN threads t ON t.id = i.thread_id \
             WHERE c.id = $1 AND c.issue_id = $2 AND i.id = c.issue_id \
               AND t.user_id = $3 AND c.reverted_at IS NULL",
            &[&request.correction_id, &issue_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    if updated == 0 {
        return Err(bad_request(format!(
            "Correction {} not found",
            request.correction_id
        )));
    }
    let response = corrections_list(&tx, user.id(), issue_id).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(response))
}

/// `POST /api/v2/comicvine/issues/{issue_id}/metadata:refresh` (Python
/// `request_provider_refresh`): an explicit, bounded synchronous hydration for
/// the *currently confirmed* identity. It never enqueues, dispatches or polls,
/// never remaps, and preserves any valid stored metadata on provider failure.
/// The confirmed mapping, reading state, ownership and order are untouched.
#[utoipa::path(
    post,
    path = "/api/v2/comicvine/issues/{issue_id}/metadata:refresh",
    params(("issue_id" = i32, Path, description = "ComicPile issue ID")),
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Confirmed identity to refresh", body = MetadataRefreshResponse),
        (status = 400, description = "Identity or correction conflict"),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 403, description = "CSRF validation failed"),
        (status = 404, description = "Issue not owned"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn refresh_metadata(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    issue_id: Result<Path<String>, PathRejection>,
) -> Result<Json<MetadataRefreshResponse>, ApiError> {
    let started = Instant::now();
    let issue_id = path_int(issue_id)?;
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    crate::queue::lock_queue(&tx, user.id()).await?;
    lock_owned_issue(&tx, user.id(), issue_id).await?;
    let identity_row = tx
        .query_opt(
            "SELECT e.external_id \
             FROM external_identities e \
             JOIN issue_external_identity_mappings m ON m.external_identity_id = e.id \
             WHERE m.issue_id = $1 AND m.status = 'confirmed' \
               AND e.provider = 'comicvine' AND e.entity_type = 'issue' \
             LIMIT 1",
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?;
    tx.commit().await.map_err(db::query_error)?;
    let comicvine_issue_id: Option<String> = identity_row.map(|row| row.get(0));
    // Release the pooled connection before hydration checks one out; on a
    // small pool holding it here would starve the awaited provider request.
    drop(connection);
    let hydration = match comicvine_issue_id.as_deref() {
        Some(expected) => hydrate_confirmed_identity_if_configured(
            &state,
            user.id(),
            issue_id,
            Some(expected),
            started,
            true,
        )
        .await
        .unwrap_or_else(|| MetadataHydration::of(MetadataHydrationOutcome::ProviderNotConfigured)),
        None => MetadataHydration::of(MetadataHydrationOutcome::NotConfirmed),
    };
    Ok(Json(MetadataRefreshResponse {
        issue_id,
        refreshed: hydration.is_terminal_success(),
        comicvine_issue_id,
        outcome: hydration.outcome,
        retry_after_seconds: hydration.retry_after_seconds,
        provider_status: hydration.provider_status,
    }))
}
