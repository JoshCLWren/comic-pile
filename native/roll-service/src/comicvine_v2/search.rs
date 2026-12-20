//! Search, roster and resolve handlers. Split from `comicvine_v2.rs` (#7428).

use super::*;

// ---------------------------------------------------------------------------
// Handlers.
// ---------------------------------------------------------------------------

/// `GET /api/v2/comicvine/search/series`.
#[utoipa::path(
    get,
    path = "/api/v2/comicvine/search/series",
    params(
        ("q" = String, Query, description = "Series title query"),
        ("limit" = Option<i32>, Query, description = "Maximum results (1-50, default 10)"),
        ("offset" = Option<i32>, Query, description = "Zero-based offset"),
        ("issue_id" = Option<i32>, Query, description = "Owned issue whose confirmed ComicVine context ranks the provider rows"),
    ),
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Paginated series search", body = ComicVineSeriesSearchResponse),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn search_series(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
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
    let (requested_limit, requested_offset) = (query.limit, query.offset);
    let discovery_context = match query.issue_id {
        Some(issue_id) => load_discovery_context(&state, user.id(), issue_id).await,
        None => None,
    };
    // A ranked search must rank the whole provider result set, not one page:
    // the client appends pages in provider order, which would put a weaker
    // page-one candidate above stronger evidence on a later page. Fetch the
    // bounded provider maximum once and return it as one complete ranked page.
    let ranked = discovery_context.is_some();
    let (provider_limit, page) = if ranked {
        (50, 1)
    } else {
        (
            requested_limit,
            i64::from(requested_offset) / i64::from(requested_limit) + 1,
        )
    };
    let key = match provider_key() {
        Some(key) if !query.q.trim().is_empty() => key,
        _ => {
            return Ok(Json(ComicVineSeriesSearchResponse::empty(
                query.q,
                requested_offset,
                requested_limit,
            )))
        }
    };
    let extra = format!(
        "&query={}&resources=volume&limit={provider_limit}&page={page}\
         &field_list=id,name,publisher,start_year,count_of_issues,site_detail_url,image,aliases",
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
            query.q,
            requested_offset,
            requested_limit,
        )));
    };
    let mut results: Vec<ComicVineSeriesResult> = rows.iter().filter_map(search_result).collect();
    let provider_result_count = results.len() as i64;
    let mut discovery = None;
    if let Some(context) = discovery_context {
        // A confirmed sibling volume and a CBL source volume are strong
        // evidence, so keep them in the ranked list even when the literal
        // search misses them. The roster also contributes issue-presence
        // evidence. Bounded and provider failures degrade to the plain search.
        // Confirmed sibling volumes are the strongest hint, so they keep their
        // order ahead of CBL source volumes when the bounded roster fetch runs.
        let mut hint_ids: Vec<i32> = Vec::new();
        for volume_id in context
            .issue
            .volume_hint_ids
            .iter()
            .chain(context.issue.source_volume_ids.iter())
        {
            if !hint_ids.contains(volume_id) {
                hint_ids.push(*volume_id);
            }
        }
        let mut extra_issues = Vec::new();
        for volume_id in hint_ids.into_iter().take(5) {
            if results
                .iter()
                .any(|result| result.comicvine_volume_id == volume_id)
            {
                continue;
            }
            let external_id = volume_id.to_string();
            if let Ok((series_info, roster)) = crate::comicvine_provider::catalog_volume_roster(
                &state.comicvine_limits,
                &state.outbound,
                &external_id,
            )
            .await
            {
                if let Some(result) = discovery_result_from_series_info(&series_info, volume_id) {
                    results.push(result);
                }
                extra_issues.extend(crate::comicvine_discovery::discovery_issues_from_roster(
                    &series_info,
                    &roster,
                    volume_id,
                ));
            }
        }
        discovery = Some(rank_search_results(
            &context.issue,
            rows,
            extra_issues,
            &mut results,
        ));
    }
    // Widened arithmetic: `offset` may be `i32::MAX` (#4636390843).
    let total = coerce_provider_i64(payload.get("number_of_total_results"))
        .unwrap_or(provider_result_count);
    let (offset, limit, has_more, next_offset) = if ranked {
        (0, 50, false, None)
    } else {
        let loaded = i64::from(requested_offset) + provider_result_count;
        let has_more = loaded < total;
        (
            requested_offset,
            requested_limit,
            has_more,
            has_more.then_some(loaded),
        )
    };
    Ok(Json(ComicVineSeriesSearchResponse {
        query: query.q,
        results,
        total_available: Some(total),
        offset,
        limit,
        has_more,
        next_offset,
        discovery,
    }))
}

/// `GET /api/v2/comicvine/series/{comicvine_volume_id}/issues`.
#[utoipa::path(
    get,
    path = "/api/v2/comicvine/series/{comicvine_volume_id}/issues",
    operation_id = "comicvine_series_issues",
    params(
        ("comicvine_volume_id" = i32, Path, description = "ComicVine volume ID"),
        ("series_name" = Option<String>, Query, description = "Pre-fetched series name"),
    ),
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Volume issue roster", body = ComicVineSeriesIssuesResponse),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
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
#[utoipa::path(
    get,
    path = "/api/v2/comicvine/resolve",
    params(("input" = String, Query, description = "Search text or ComicVine URL")),
    tag = "comicvine-v2",
    responses(
        (status = 200, description = "Resolved input", body = ComicVineResolveResponse),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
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
