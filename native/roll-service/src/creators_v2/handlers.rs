//! HTTP handlers and contract route registration.

use super::*;

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

pub(super) fn validation_failed() -> ApiError {
    ApiError::Unprocessable("Validation failed".into())
}

pub(super) fn page_params(
    limit: Option<i64>,
    offset: Option<i64>,
    default_limit: i64,
    max_limit: i64,
) -> Result<(usize, usize), ApiError> {
    let limit = limit.unwrap_or(default_limit);
    if !(1..=max_limit).contains(&limit) {
        return Err(validation_failed());
    }
    let offset = offset.unwrap_or(0);
    if offset < 0 {
        return Err(validation_failed());
    }
    Ok((limit as usize, offset as usize))
}

pub(super) fn summary_ids(keys: &[String]) -> Vec<i64> {
    keys.iter()
        .filter_map(|key| parse_creator_key(key))
        .collect()
}

pub(super) fn drilldown_page(
    page: Option<i64>,
    page_size: Option<i64>,
) -> Result<(i64, i64), ApiError> {
    let page = page.unwrap_or(1);
    let page_size = page_size.unwrap_or(50);
    if page < 1 || !(1..=200).contains(&page_size) {
        return Err(validation_failed());
    }
    Ok((page, page_size))
}

/// List the creators in the reader's library.
#[utoipa::path(get, path = "/api/v2/creators", tag = "creators", operation_id = "creators_list",
    params(CreatorListQuery),
    responses((status = 200, description = "Creator list", body = CreatorListResponse),
        (status = 422, description = "Invalid filters"),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn list_creators(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    query: Result<Query<CreatorListQuery>, QueryRejection>,
) -> Result<Json<CreatorListResponse>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    let user_id = resolve_user_id(&state, &claims).await?;
    let (limit, offset) = page_params(query.limit, query.offset, 20, 50)?;
    let min_ratings = query.min_ratings.unwrap_or(0).max(0);
    let sort = query.sort.unwrap_or_else(|| "name".to_string());
    let search = query
        .search
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(|value| {
            if value.chars().count() > 100 {
                value.chars().take(100).collect()
            } else {
                value
            }
        });
    if query.cursor.is_some() && offset != 0 {
        return Err(bad_request("Use cursor or legacy offset, not both"));
    }
    Ok(Json(
        list_page::list_creators_page(
            &state,
            user_id,
            list_page::ListPageQuery {
                search: search.as_deref(),
                requested_sort: &sort,
                limit: limit as i64,
                min_ratings,
                cursor_token: query.cursor.as_deref(),
                legacy_offset: offset as i64,
            },
        )
        .await?,
    ))
}

/// Summarize the requested creators.
#[utoipa::path(get, path = "/api/v2/creators/summaries", tag = "creators", operation_id = "creators_summaries",
    params(CreatorKeysQuery),
    responses((status = 200, description = "Creator summaries", body = CreatorSummariesResponse),
        (status = 400, description = "Invalid creator keys"),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn get_summaries(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    query: Result<Query<CreatorKeysQuery>, QueryRejection>,
) -> Result<Json<CreatorSummariesResponse>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    let keys = validate_summary_keys(query.keys.as_deref())?;
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(
        &state,
        user_id,
        LibraryScope::Creators(summary_ids(&keys)),
        false,
    )
    .await?;
    Ok(Json(build_summaries(&library, &keys)))
}

/// Read one creator's detail page.
#[utoipa::path(get, path = "/api/v2/creators/{creator_key}", tag = "creators", operation_id = "creators_detail",
    params(
        ("creator_key" = String, Path, description = "Canonical creator key"),
        CreatorPageQuery
    ),
    responses((status = 200, description = "Creator detail", body = CreatorDetailResponse),
        (status = 400, description = "Invalid key"),
        (status = 404, description = "Creator not found"),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn get_detail(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Path(creator_key): Path<String>,
    query: Result<Query<CreatorPageQuery>, QueryRejection>,
) -> Result<Json<CreatorDetailResponse>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    let Some(creator_id) = parse_creator_key(&creator_key) else {
        return Err(bad_request("Invalid creator key format"));
    };
    let (limit, offset) = page_params(query.limit, query.offset, 50, 100)?;
    let page = match query.cursor.as_deref() {
        None => DetailPage::Legacy(offset),
        Some(_) if offset != 0 => return Err(bad_request("Use cursor or legacy offset, not both")),
        Some("") => DetailPage::Seek(None),
        Some(token) => DetailPage::Seek(Some(page_cursor::DetailCursor::decode(token)?)),
    };
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(
        &state,
        user_id,
        LibraryScope::Creators(vec![creator_id]),
        false,
    )
    .await?;
    let owner = attribution(&library, creator_id)
        .ok_or_else(|| not_found(format!("Creator {creator_key} not found in your library")))?;
    Ok(Json(build_detail(
        &library,
        &creator_key,
        creator_id,
        &owner,
        limit,
        page,
    )))
}

/// List a creator's issues in one series.
#[utoipa::path(get, path = "/api/v2/creators/{creator_key}/series/{series_key}/issues", tag = "creators", operation_id = "creators_series_issues",
    params(
        ("creator_key" = String, Path, description = "Canonical creator key"),
        ("series_key" = String, Path, description = "Series key"),
        CreatorSeriesIssuesQuery
    ),
    responses((status = 200, description = "Creator series issues", body = CreatorSeriesIssueListResponse),
        (status = 400, description = "Invalid keys"),
        (status = 404, description = "Series not found"),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn get_series_issues(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Path((creator_key, series_key)): Path<(String, String)>,
    query: Result<Query<CreatorSeriesIssuesQuery>, QueryRejection>,
) -> Result<Json<CreatorSeriesIssueListResponse>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    let Some(creator_id) = parse_creator_key(&creator_key) else {
        return Err(bad_request("Invalid creator key format"));
    };
    let Some(thread_id) = parse_series_key(&series_key) else {
        return Err(bad_request("Invalid series key format"));
    };
    let (limit, offset) = page_params(query.limit, query.offset, 50, 100)?;
    let page = match query.cursor.as_deref() {
        None => IssuePage::Legacy(offset),
        Some(_) if offset != 0 => return Err(bad_request("Use cursor or legacy offset, not both")),
        Some("") => IssuePage::Seek(None),
        Some(token) => IssuePage::Seek(Some(page_cursor::decode_issue_cursor(token)?)),
    };
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(
        &state,
        user_id,
        LibraryScope::Creators(vec![creator_id]),
        false,
    )
    .await?;
    if attribution(&library, creator_id).is_none() {
        return Err(not_found(format!(
            "Creator {creator_key} not found in your library"
        )));
    }
    let response = build_series_issues(&library, creator_id, thread_id, limit, page)
        .ok_or_else(|| not_found(format!("Series {series_key} not found in your library")))?;
    Ok(Json(response))
}

/// Compare the requested creators side by side.
#[utoipa::path(get, path = "/api/v2/creators/compare", tag = "creators", operation_id = "creators_compare",
    params(CreatorKeysQuery),
    responses((status = 200, description = "Creator comparison", body = CreatorComparisonResponse),
        (status = 400, description = "Invalid creator keys"),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn get_comparison(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    query: Result<Query<CreatorKeysQuery>, QueryRejection>,
) -> Result<Json<CreatorComparisonResponse>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    let keys = validate_comparison_keys(query.keys.as_deref())?;
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(
        &state,
        user_id,
        LibraryScope::Creators(summary_ids(&keys)),
        false,
    )
    .await?;
    Ok(Json(build_comparison(&library, &keys)))
}

/// List creator discoveries from the reader's library.
#[utoipa::path(get, path = "/api/v2/creators/discoveries", tag = "creators", operation_id = "creators_discoveries",
    responses((status = 200, description = "Creator discoveries", body = CreatorDiscoveryResponse),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn get_discoveries(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
) -> Result<Json<CreatorDiscoveryResponse>, ApiError> {
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(&state, user_id, LibraryScope::Full, false).await?;
    Ok(Json(build_discoveries(&library)))
}

/// List creator pairings and how the reader rated them.
#[utoipa::path(get, path = "/api/v2/creators/team-chemistry", tag = "creators", operation_id = "creators_team_chemistry",
    responses((status = 200, description = "Creator team chemistry", body = CreatorTeamChemistryResponse),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn get_team_chemistry(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
) -> Result<Json<CreatorTeamChemistryResponse>, ApiError> {
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(&state, user_id, LibraryScope::Full, false).await?;
    Ok(Json(build_team_chemistry(&library)))
}

/// Drill into one creator metric.
#[utoipa::path(get, path = "/api/v2/creators/{creator_key}/metrics/{metric_type}", tag = "creators", operation_id = "creators_metric_drilldown",
    params(
        ("creator_key" = String, Path, description = "Canonical creator key"),
        ("metric_type" = String, Path, description = "Metric type"),
        CreatorMetricQuery
    ),
    responses((status = 200, description = "Creator metric drilldown", body = CreatorMetricDrilldown),
        (status = 400, description = "Invalid metric"),
        (status = 404, description = "Metric not available"),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn get_metric_drilldown(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Path((creator_key, metric_type)): Path<(String, String)>,
    query: Result<Query<CreatorMetricQuery>, QueryRejection>,
) -> Result<Json<CreatorMetricDrilldown>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    let Some(creator_id) = parse_creator_key(&creator_key) else {
        return Err(bad_request(format!(
            "Invalid creator key format: {creator_key}"
        )));
    };
    let (page, page_size) = drilldown_page(query.page, query.page_size)?;
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(
        &state,
        user_id,
        LibraryScope::Creators(vec![creator_id]),
        true,
    )
    .await?;
    let result = build_drilldown(
        &library,
        creator_id,
        &creator_key,
        &metric_type,
        query.role.as_deref(),
        query.rating_value.as_deref(),
        query.series_key.as_deref(),
        page,
        page_size,
    )?;
    Ok(Json(result))
}

/// Drill into one bucket of a creator's rating distribution.
#[utoipa::path(get, path = "/api/v2/creators/{creator_key}/metrics/rating-distribution/{rating_value}", tag = "creators", operation_id = "creators_rating_distribution_drilldown",
    params(
        ("creator_key" = String, Path, description = "Canonical creator key"),
        ("rating_value" = String, Path, description = "Rating value"),
        CreatorMetricPageQuery
    ),
    responses((status = 200, description = "Rating distribution drilldown", body = CreatorMetricDrilldown),
        (status = 400, description = "Invalid value"),
        (status = 404, description = "Not available"),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn get_rating_distribution_drilldown(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Path((creator_key, rating_value)): Path<(String, String)>,
    query: Result<Query<CreatorMetricPageQuery>, QueryRejection>,
) -> Result<Json<CreatorMetricDrilldown>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    let Some(creator_id) = parse_creator_key(&creator_key) else {
        return Err(bad_request(format!(
            "Invalid creator key format: {creator_key}"
        )));
    };
    let (page, page_size) = drilldown_page(query.page, query.page_size)?;
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(
        &state,
        user_id,
        LibraryScope::Creators(vec![creator_id]),
        true,
    )
    .await?;
    let result = build_drilldown(
        &library,
        creator_id,
        &creator_key,
        "rating-distribution",
        None,
        Some(&rating_value),
        None,
        page,
        page_size,
    )
    .map_err(|error| {
        if error.status() == StatusCode::NOT_FOUND {
            not_found(format!(
                "Rating distribution {rating_value} not available for creator {creator_key}"
            ))
        } else {
            error
        }
    })?;
    Ok(Json(result))
}

/// Drill into one of a creator's roles.
#[utoipa::path(get, path = "/api/v2/creators/{creator_key}/metrics/role-stats/{role}", tag = "creators", operation_id = "creators_role_drilldown",
    params(
        ("creator_key" = String, Path, description = "Canonical creator key"),
        ("role" = String, Path, description = "Creator role"),
        CreatorMetricPageQuery
    ),
    responses((status = 200, description = "Role drilldown", body = CreatorMetricDrilldown),
        (status = 400, description = "Invalid role"),
        (status = 404, description = "Not available"),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn get_role_drilldown(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Path((creator_key, role)): Path<(String, String)>,
    query: Result<Query<CreatorMetricPageQuery>, QueryRejection>,
) -> Result<Json<CreatorMetricDrilldown>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    let Some(creator_id) = parse_creator_key(&creator_key) else {
        return Err(bad_request(format!(
            "Invalid creator key format: {creator_key}"
        )));
    };
    let (page, page_size) = drilldown_page(query.page, query.page_size)?;
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(
        &state,
        user_id,
        LibraryScope::Creators(vec![creator_id]),
        true,
    )
    .await?;
    let result = build_drilldown(
        &library,
        creator_id,
        &creator_key,
        "role-stats",
        Some(&role),
        None,
        None,
        page,
        page_size,
    )
    .map_err(|error| {
        if error.status() == StatusCode::NOT_FOUND {
            not_found(format!(
                "Role {role} not available for creator {creator_key}"
            ))
        } else {
            error
        }
    })?;
    Ok(Json(result))
}

/// Drill into one series in a creator's series stats.
#[utoipa::path(get, path = "/api/v2/creators/{creator_key}/metrics/series-stats/{series_key}", tag = "creators", operation_id = "creators_series_drilldown",
    params(
        ("creator_key" = String, Path, description = "Canonical creator key"),
        ("series_key" = String, Path, description = "Series key"),
        CreatorMetricPageQuery
    ),
    responses((status = 200, description = "Series drilldown", body = CreatorMetricDrilldown),
        (status = 400, description = "Invalid series"),
        (status = 404, description = "Not available"),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub async fn get_series_drilldown(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Path((creator_key, series_key)): Path<(String, String)>,
    query: Result<Query<CreatorMetricPageQuery>, QueryRejection>,
) -> Result<Json<CreatorMetricDrilldown>, ApiError> {
    let Query(query) = query.map_err(|_| validation_failed())?;
    let Some(creator_id) = parse_creator_key(&creator_key) else {
        return Err(bad_request(format!(
            "Invalid creator key format: {creator_key}"
        )));
    };
    let (page, page_size) = drilldown_page(query.page, query.page_size)?;
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(
        &state,
        user_id,
        LibraryScope::Creators(vec![creator_id]),
        true,
    )
    .await?;
    let result = build_drilldown(
        &library,
        creator_id,
        &creator_key,
        "series-stats",
        None,
        None,
        Some(&series_key),
        page,
        page_size,
    )
    .map_err(|error| {
        if error.status() == StatusCode::NOT_FOUND {
            not_found(format!(
                "Series {series_key} not available for creator {creator_key}"
            ))
        } else {
            error
        }
    })?;
    Ok(Json(result))
}

// ---------------------------------------------------------------------------
// Focused unit tests for the pure, wire-shaping analytics
// ---------------------------------------------------------------------------
