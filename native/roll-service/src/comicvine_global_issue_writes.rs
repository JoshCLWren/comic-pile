use crate::{db, ApiError};
use tokio_postgres::Transaction;

// ---------------------------------------------------------------------------
// Global ComicVine issue mapping writes (#6518).
// ---------------------------------------------------------------------------

pub(crate) async fn global_issue_context(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
) -> Result<(String, String), ApiError> {
    let row = tx
        .query_one(
            "SELECT t.title, i.issue_number FROM issues i              JOIN threads t ON t.id = i.thread_id              WHERE i.id = $1 AND t.user_id = $2",
            &[&issue_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok((row.get(0), row.get(1)))
}

pub(crate) async fn identity_metadata(
    tx: &Transaction<'_>,
    identity_id: i32,
) -> Result<(Option<String>, Option<i32>), ApiError> {
    let row = tx
        .query_opt(
            "SELECT metadata_json->>'publisher',                     NULLIF(metadata_json->>'start_year', '')::integer              FROM external_identities WHERE id = $1",
            &[&identity_id],
        )
        .await
        .map_err(db::query_error)?;
    match row {
        Some(row) => Ok((row.get(0), row.get(1))),
        None => Ok((None, None)),
    }
}

pub(crate) async fn user_is_admin_tx(tx: &Transaction<'_>, user_id: i32) -> Result<bool, ApiError> {
    let row = tx
        .query_opt("SELECT is_admin FROM users WHERE id = $1", &[&user_id])
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|r| r.get::<_, bool>(0)).unwrap_or(false))
}

pub(crate) async fn has_personal_confirmed_mapping(
    tx: &Transaction<'_>,
    issue_id: i32,
) -> Result<bool, ApiError> {
    let count: i64 = tx
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings              WHERE issue_id = $1 AND status = 'confirmed'",
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    Ok(count > 0)
}

pub(crate) async fn issue_identity_id(tx: &Transaction<'_>, comicvine_issue_id: i32) -> Result<i32, ApiError> {
    let external_id = comicvine_issue_id.to_string();
    let row = tx
        .query_one(
            "SELECT id FROM external_identities              WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = $1",
            &[&external_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.get(0))
}

pub(crate) async fn lookup_series_mapping_id(
    tx: &Transaction<'_>,
    publisher: Option<&str>,
    thread_title: &str,
    start_year: Option<i32>,
) -> Result<Option<i32>, ApiError> {
    let series_key =
        crate::comicvine_global_identity::series_edition_key(publisher, thread_title, start_year);
    let Some(key) = series_key else {
        return Ok(None);
    };
    let row = tx
        .query_opt(
            "SELECT id FROM global_comicvine_series_mappings WHERE edition_key = $1",
            &[&key],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|r| r.get(0)))
}

/// Confirm path: write/update the global issue mapping. A disagreeing
/// confirmed global mapping is preserved and a conflict record is inserted;
/// confirm never overwrites an existing confirmed global mapping.
pub(crate) async fn write_global_issue_on_confirm(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    external_identity_id: i32,
    comicvine_issue_id: i32,
) -> Result<(), ApiError> {
    let (thread_title, issue_number) = global_issue_context(tx, user_id, issue_id).await?;
    let (publisher, start_year) = identity_metadata(tx, external_identity_id).await?;
    let Some(edition_key) = crate::comicvine_global_identity::issue_edition_key(
        publisher.as_deref(),
        &thread_title,
        start_year,
        &issue_number,
    ) else {
        return Ok(());
    };
    // Serialize concurrent writers for this edition.
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext($1)::bigint)",
        &[&edition_key],
    )
    .await
    .map_err(db::query_error)?;

    let existing: Option<(i32, i32, String)> = tx
        .query_opt(
            "SELECT id, external_identity_id, status              FROM global_comicvine_issue_mappings WHERE edition_key = $1",
            &[&edition_key],
        )
        .await
        .map_err(db::query_error)?
        .map(|r| (r.get(0), r.get(1), r.get(2)));

    let identity_key = crate::comicvine_global_identity::comicvine_issue_identity_key(
        &comicvine_issue_id.to_string(),
    );
    let publisher_key = crate::comicvine_global_identity::publisher_key(publisher.as_deref());
    let volume_key = crate::comicvine_global_identity::volume_run_key(&thread_title, start_year);
    let issue_number_key = crate::comicvine_global_identity::issue_number_key(&issue_number);
    let series_mapping_id =
        lookup_series_mapping_id(tx, publisher.as_deref(), &thread_title, start_year).await?;

    if let Some((existing_id, existing_ext, existing_status)) = existing {
        if existing_ext != external_identity_id {
            // Record competing evidence; preserve the winning mapping.
            tx.execute(
                "INSERT INTO global_comicvine_mapping_conflicts                     (mapping_kind, edition_key, winning_issue_mapping_id,                      competing_identity_key, competing_external_identity_id, reason,                      evidence_json, resolved_at, created_at)                  VALUES ('issue', $1, $2, $3, $4, 'conflicting_confirmation',                          '{}'::jsonb, NULL, now())                  ON CONFLICT (mapping_kind, edition_key, competing_identity_key) DO NOTHING",
                &[
                    &edition_key,
                    &existing_id,
                    &identity_key,
                    &external_identity_id,
                ],
            )
            .await
            .map_err(db::query_error)?;
        }
        // Do not overwrite a confirmed global mapping on confirm.
        if existing_status != "confirmed" {
            tx.execute(
                "UPDATE global_comicvine_issue_mappings                  SET identity_key = $2, external_identity_id = $3,                      series_mapping_id = COALESCE($4, series_mapping_id),                      publisher_key = $5, volume_key = $6, issue_number_key = $7,                      status = 'confirmed', provenance_source = 'user_confirmed',                      confidence = 1.0, updated_at = now()                  WHERE id = $1",
                &[
                    &existing_id,
                    &identity_key,
                    &external_identity_id,
                    &series_mapping_id,
                    &publisher_key,
                    &volume_key,
                    &issue_number_key,
                ],
            )
            .await
            .map_err(db::query_error)?;
        }
    } else {
        tx.execute(
            "INSERT INTO global_comicvine_issue_mappings                 (identity_key, external_identity_id, edition_key, series_mapping_id,                  publisher_key, volume_key, issue_number_key, status,                  provenance_source, confidence, evidence_json, created_at, updated_at)              VALUES ($1, $2, $3, $4, $5, $6, $7, 'confirmed',                      'user_confirmed', 1.0, '{}'::jsonb, now(), now())              ON CONFLICT (external_identity_id) DO UPDATE SET                  edition_key = EXCLUDED.edition_key,                  identity_key = EXCLUDED.identity_key,                  updated_at = now()",
            &[
                &identity_key,
                &external_identity_id,
                &edition_key,
                &series_mapping_id,
                &publisher_key,
                &volume_key,
                &issue_number_key,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }

    // Link the personal issue to the canonical global mapping.
    let mapping_id: i32 = tx
        .query_one(
            "SELECT id FROM global_comicvine_issue_mappings WHERE edition_key = $1",
            &[&edition_key],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = $1 WHERE id = $2",
        &[&mapping_id, &issue_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Replace path: overwrite the global mapping with the new identity (correction),
/// recording a conflict for the previous identity. Caller must enforce authority.
pub(crate) async fn write_global_issue_on_replace(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    old_external_identity_id: Option<i32>,
    new_external_identity_id: i32,
    comicvine_issue_id: i32,
) -> Result<(), ApiError> {
    let (thread_title, issue_number) = global_issue_context(tx, user_id, issue_id).await?;
    let (publisher, start_year) = identity_metadata(tx, new_external_identity_id).await?;
    let Some(edition_key) = crate::comicvine_global_identity::issue_edition_key(
        publisher.as_deref(),
        &thread_title,
        start_year,
        &issue_number,
    ) else {
        return Ok(());
    };
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext($1)::bigint)",
        &[&edition_key],
    )
    .await
    .map_err(db::query_error)?;

    let existing: Option<(i32, i32)> = tx
        .query_opt(
            "SELECT id, external_identity_id FROM global_comicvine_issue_mappings WHERE edition_key = $1",
            &[&edition_key],
        )
        .await
        .map_err(db::query_error)?
        .map(|r| (r.get(0), r.get(1)));

    let identity_key = crate::comicvine_global_identity::comicvine_issue_identity_key(
        &comicvine_issue_id.to_string(),
    );
    let publisher_key = crate::comicvine_global_identity::publisher_key(publisher.as_deref());
    let volume_key = crate::comicvine_global_identity::volume_run_key(&thread_title, start_year);
    let issue_number_key = crate::comicvine_global_identity::issue_number_key(&issue_number);
    let series_mapping_id =
        lookup_series_mapping_id(tx, publisher.as_deref(), &thread_title, start_year).await?;

    if let Some((existing_id, existing_ext)) = existing {
        if existing_ext != new_external_identity_id {
            // Record the previous identity as competing evidence.
            let competing_identity_key = if let Some(old) = old_external_identity_id {
                // find its external id string
                old.to_string()
            } else {
                existing_ext.to_string()
            };
            // Use identity key of existing mapping's external identity.
            let existing_identity_key: String = tx
                .query_one(
                    "SELECT identity_key FROM global_comicvine_issue_mappings WHERE id = $1",
                    &[&existing_id],
                )
                .await
                .map_err(db::query_error)?
                .get(0);
            tx.execute(
                "INSERT INTO global_comicvine_mapping_conflicts                     (mapping_kind, edition_key, winning_issue_mapping_id,                      competing_identity_key, competing_external_identity_id, reason,                      evidence_json, resolved_at, created_at)                  VALUES ('issue', $1, $2, $3, $4, 'conflicting_confirmation',                          '{}'::jsonb, NULL, now())                  ON CONFLICT (mapping_kind, edition_key, competing_identity_key) DO NOTHING",
                &[
                    &edition_key,
                    &existing_id,
                    &existing_identity_key,
                    &existing_ext,
                ],
            )
            .await
            .map_err(db::query_error)?;
            let _ = competing_identity_key;
        }
        tx.execute(
            "UPDATE global_comicvine_issue_mappings              SET identity_key = $2, external_identity_id = $3,                  series_mapping_id = COALESCE($4, series_mapping_id),                  publisher_key = $5, volume_key = $6, issue_number_key = $7,                  status = 'confirmed', provenance_source = 'user_confirmed',                  confidence = 1.0, updated_at = now()              WHERE id = $1",
            &[
                &existing_id,
                &identity_key,
                &new_external_identity_id,
                &series_mapping_id,
                &publisher_key,
                &volume_key,
                &issue_number_key,
            ],
        )
        .await
        .map_err(db::query_error)?;
    } else {
        tx.execute(
            "INSERT INTO global_comicvine_issue_mappings                 (identity_key, external_identity_id, edition_key, series_mapping_id,                  publisher_key, volume_key, issue_number_key, status,                  provenance_source, confidence, evidence_json, created_at, updated_at)              VALUES ($1, $2, $3, $4, $5, $6, $7, 'confirmed',                      'user_confirmed', 1.0, '{}'::jsonb, now(), now())",
            &[
                &identity_key,
                &new_external_identity_id,
                &edition_key,
                &series_mapping_id,
                &publisher_key,
                &volume_key,
                &issue_number_key,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }

    let mapping_id: i32 = tx
        .query_one(
            "SELECT id FROM global_comicvine_issue_mappings WHERE edition_key = $1",
            &[&edition_key],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = $1 WHERE id = $2",
        &[&mapping_id, &issue_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Remove path: mark the global mapping unresolved.
pub(crate) async fn write_global_issue_on_remove(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    identity_id: Option<i32>,
) -> Result<(), ApiError> {
    let Some(identity_id) = identity_id else {
        return Ok(());
    };

    let (thread_title, issue_number) = global_issue_context(tx, user_id, issue_id).await?;
    let (publisher, start_year) = identity_metadata(tx, identity_id).await?;
    let Some(edition_key) = crate::comicvine_global_identity::issue_edition_key(
        publisher.as_deref(),
        &thread_title,
        start_year,
        &issue_number,
    ) else {
        return Ok(());
    };
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext($1)::bigint)",
        &[&edition_key],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE global_comicvine_issue_mappings          SET status = 'unresolved', confidence = NULL, updated_at = now()          WHERE edition_key = $1",
        &[&edition_key],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = NULL WHERE id = $1",
        &[&issue_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// `GET /api/v2/comicvine/search/series`.
pub async fn search_series(
    State(state): State<Arc<AppState>>,
    _user: AuthenticatedUser,
    query: Result<Query<SearchQuery>, QueryRejection>,
) -> Result<Json<ComicVineSeriesSearchResponse>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    // Python `Query(min_length=1, max_length=200)`, `limit` ge=1 le=50, `offset` ge=0.
    if query.q.is_empty() || query.q.chars().count() > 200 {
        return Err(unprocessable("q length out of range"));
    }
    if !(1..=50).contains(&query.limit) {
        return Err(unprocessable("limit out of range"));
    }
    if query.offset < 0 {
        return Err(unprocessable("offset out of range"));
    }
    let (limit, offset) = (query.limit, query.offset);
    let page = i64::from(offset) / i64::from(limit) + 1;
    let key = match provider_key() {
        Some(key) if !query.q.trim().is_empty() => key,
        _ => {
            return Ok(Json(ComicVineSeriesSearchResponse::empty(
                query.q, offset, limit,
            )))
        }
    };
    let extra = format!(
        "&query={}&resources=volume&limit={limit}&page={page}\
         &field_list=id,name,publisher,start_year,count_of_issues,site_detail_url,image",
        encode_query(&query.q)
    );
    // Python lets provider errors escape to the global handler: a generic 500.
    let payload = state
        .comicvine_limits
        .call(&state.outbound, "search", &extra, &key)
        .await
        .map_err(|failure| {
            tracing::warn!(?failure, "comicvine series search failed");
            ApiError::Internal("Internal server error".to_owned())
        })?;
    let Some(rows) = payload.get("results").and_then(Value::as_array) else {
        return Ok(Json(ComicVineSeriesSearchResponse::empty(
            query.q, offset, limit,
        )));
    };
    let results: Vec<ComicVineSeriesResult> = rows.iter().filter_map(search_result).collect();
    // Widened arithmetic: `offset` may be `i32::MAX` (#4636390843).
    let total =
        coerce_provider_i64(payload.get("number_of_total_results")).unwrap_or(results.len() as i64);
    let loaded = i64::from(offset) + results.len() as i64;
    let has_more = loaded < total;
    Ok(Json(ComicVineSeriesSearchResponse {
        query: query.q,
        results,
        total_available: Some(total),
        offset,
        limit,
        has_more,
        next_offset: has_more.then_some(loaded),
    }))
}

/// `GET /api/v2/comicvine/series/{comicvine_volume_id}/issues`.
pub async fn series_issues(
    State(state): State<Arc<AppState>>,
    _user: AuthenticatedUser,
    comicvine_volume_id: Result<Path<String>, PathRejection>,
    query: Result<Query<SeriesIssuesQuery>, QueryRejection>,
) -> Result<Json<ComicVineSeriesIssuesResponse>, ApiError> {
    let volume_id = path_int(comicvine_volume_id)?;
    let Query(query) = query.map_err(|_| validation_failed())?;
    let key = provider_key();
    Ok(Json(
        series_issues_response(&state, volume_id, query.series_name, key.as_deref()).await,
    ))
}

/// `GET /api/v2/comicvine/resolve`.
pub async fn resolve_input(
    State(state): State<Arc<AppState>>,
    _user: AuthenticatedUser,
    query: Result<Query<ResolveQuery>, QueryRejection>,
) -> Result<Json<ComicVineResolveResponse>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    // Python `Query(min_length=1, max_length=1000)`.
    if query.input.is_empty() || query.input.chars().count() > 1000 {
        return Err(unprocessable("resolve input length out of range"));
    }
    let input = query.input;
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Json(ComicVineResolveResponse::bare(input, "search", None)));
    }
    let Some(parsed) = parse_comicvine_url(trimmed) else {
        let error = looks_like_url(trimmed).then_some(NOT_A_COMICVINE_URL);
        return Ok(Json(ComicVineResolveResponse::bare(input, "search", error)));
    };
    let Some(key) = provider_key() else {
        return Ok(Json(ComicVineResolveResponse::bare(
            input,
            parsed.kind(),
            Some(PROVIDER_NOT_CONFIGURED),
        )));
    };
    let mut response = ComicVineResolveResponse::bare(input, parsed.kind(), None);
    let resolved = match parsed {
        ParsedResource::Issue(id) => state
            .comicvine_limits
            .call(
                &state.outbound,
                &format!("issue/4000-{id}"),
                &format!("&field_list={}", crate::comicvine_provider::FIELDS),
                &key,
            )
            .await
            .ok()
            .and_then(|payload| resolved_issue(payload.get("results")?, id))
            .map(|issue| response.issue = Some(issue)),
        ParsedResource::Volume(id) => {
            match provider_volume(&state, id, &key)
                .await
                .ok()
                .and_then(|result| resolved_volume(&result, id))
            {
                Some(volume) => {
                    let name = volume.name.clone();
                    response.issues = series_issues_response(&state, id, name, Some(&key))
                        .await
                        .issues;
                    response.volume = Some(volume);
                    Some(())
                }
                None => None,
            }
        }
    };
    if resolved.is_none() {
        tracing::warn!(kind = parsed.kind(), "comicvine resolve failed");
        response.validation_error = Some(RESOLVE_FAILED.to_owned());
    }
    Ok(Json(response))
}

/// `GET /api/v2/comicvine/issues/{issue_id}/identity`.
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
