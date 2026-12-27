use super::*;

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

/// List active CBL source lists, optionally filtered by name.
#[instrument(skip(state, _auth))]
#[utoipa::path(
    get,
    path = "/api/v1/issue-identity/cbl-sources",
    tag = "issue-identity",
    params(
        ("q" = Option<String>, Query, description = "Case-insensitive list-name filter, max 200 characters"),
        ("limit" = Option<i32>, Query, description = "Maximum results, 1-100 (default 25)"),
    ),
    responses(
        (status = 200, description = "Active CBL source lists", body = Vec<CblSourceListDiscoveryItem>),
        (status = 422, description = "Query failed validation", body = crate::cbl_catalog::ValidationErrorResponse),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn discover_cbl_source_lists(
    State(state): State<Arc<AppState>>,
    _auth: AuthenticatedUser,
    Query(params): Query<DiscoverCblSourcesParams>,
) -> Result<Json<Vec<CblSourceListDiscoveryItem>>, IdentityError> {
    let mut validation_errors = Vec::new();
    if let Some(ref q) = params.q {
        if q.chars().count() > MAX_SEARCH_LENGTH {
            validation_errors.push(too_long("q", q, MAX_SEARCH_LENGTH, "query"));
        }
    }
    let limit = match parse_int("limit", params.limit.as_deref(), 25, 1, MAX_DISCOVERY_LIMIT) {
        Ok(limit) => limit,
        Err(errors) => {
            validation_errors.extend(errors);
            return Err(IdentityError::Validation(validation_errors));
        }
    };
    if !validation_errors.is_empty() {
        return Err(IdentityError::Validation(validation_errors));
    }

    let pool = checkout(&state).await?;
    let term = params.q.as_deref().unwrap_or("").trim();

    let sql = if term.is_empty() {
        r#"
        SELECT csl.id, csl.name, csl.source_path, cs.repository,
               csl.declared_issue_count, csl.content_hash, csl.revision_sha,
               (SELECT COUNT(*)::int FROM cbl_source_entries e WHERE e.list_id = csl.id) AS entry_count
        FROM cbl_source_lists csl
        JOIN cbl_sources cs ON cs.id = csl.source_id
        WHERE csl.active = true
        ORDER BY csl.name ASC, csl.source_path ASC, csl.id ASC
        LIMIT $1
        "#
    } else {
        r#"
        SELECT csl.id, csl.name, csl.source_path, cs.repository,
               csl.declared_issue_count, csl.content_hash, csl.revision_sha,
               (SELECT COUNT(*)::int FROM cbl_source_entries e WHERE e.list_id = csl.id) AS entry_count
        FROM cbl_source_lists csl
        JOIN cbl_sources cs ON cs.id = csl.source_id
        WHERE csl.active = true
          AND (csl.name ILIKE $1 ESCAPE '\' OR csl.source_path ILIKE $1 ESCAPE '\')
        ORDER BY csl.name ASC, csl.source_path ASC, csl.id ASC
        LIMIT $2
        "#
    };

    let rows = if term.is_empty() {
        pool.run_query(sql, &[&limit]).await
    } else {
        let pattern = format!("%{}%", escape_like(term));
        pool.run_query(sql, &[&pattern, &limit]).await
    }
    .map_err(|error| {
        tracing::error!(
            error_kind = crate::error_kind(&error),
            "CBL source discovery failed"
        );
        ApiError::Internal("CBL source discovery failed".to_string())
    })?;

    let items = rows
        .into_iter()
        .map(|row| CblSourceListDiscoveryItem {
            id: row.get(0),
            name: row.get(1),
            source_path: row.get(2),
            source_repository: public_cbl_repository(row.get::<_, &str>(3)),
            declared_issue_count: row.get(4),
            entry_count: Some(row.get(7)),
            content_hash: row.get(5),
            revision_sha: row.get(6),
        })
        .collect();

    Ok(Json(items))
}

/// Read one CBL source list with a bounded page of its entries.
#[instrument(skip(state, _auth))]
#[utoipa::path(
    get,
    path = "/api/v1/issue-identity/cbl-sources/{list_id}",
    tag = "issue-identity",
    params(
        ("list_id" = i32, Path, description = "CBL source list identifier"),
        ("offset" = Option<i32>, Query, description = "Inclusive entry position cursor (default 0)"),
        ("limit" = Option<i32>, Query, description = "Entry limit, 1-2000 (default 1000)"),
    ),
    responses(
        (status = 200, description = "CBL source list with a bounded page of entries", body = CblSourceListDetail),
        (status = 404, description = "CBL source list not found"),
        (status = 422, description = "Query failed validation", body = crate::cbl_catalog::ValidationErrorResponse),
        (status = 503, description = "Database temporarily unavailable"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_cbl_source_list(
    State(state): State<Arc<AppState>>,
    _auth: AuthenticatedUser,
    Path(list_id): Path<i32>,
    Query(params): Query<GetCblSourceListParams>,
) -> Result<Json<CblSourceListDetail>, IdentityError> {
    let offset = match parse_int("offset", params.offset.as_deref(), 0, 0, i64::MAX) {
        Ok(offset) => offset,
        Err(errors) => return Err(IdentityError::Validation(errors)),
    };
    let limit = match parse_int("limit", params.limit.as_deref(), 1000, 1, MAX_ENTRIES_LIMIT) {
        Ok(limit) => limit,
        Err(errors) => return Err(IdentityError::Validation(errors)),
    };

    let pool = checkout(&state).await?;
    Ok(Json(
        load_cbl_source_detail(&pool, list_id, offset, limit).await?,
    ))
}

/// Find shared-catalog CBL occurrences of one Comic Vine issue.
#[instrument(skip(state, _auth))]
#[utoipa::path(
    get,
    path = "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/{comicvine_issue_id}",
    tag = "issue-identity",
    params(
        ("comicvine_issue_id" = String, Path, description = "Comic Vine issue identifier, max 100 characters"),
        ("offset" = Option<i32>, Query, description = "Retired; only 0 is accepted"),
        ("limit" = Option<i32>, Query, description = "Occurrence limit, 1-200 (default 50)"),
    ),
    responses(
        (status = 200, description = "Shared-catalog occurrences for the Comic Vine issue", body = CblComicvineOccurrencePage),
        (status = 422, description = "Identifier or query failed validation", body = crate::cbl_catalog::ValidationErrorResponse),
        (status = 503, description = "Database temporarily unavailable"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn find_cbl_sources_by_comicvine_issue(
    State(state): State<Arc<AppState>>,
    _auth: AuthenticatedUser,
    Path(comicvine_issue_id): Path<String>,
    Query(params): Query<CblOccurrenceParams>,
) -> Result<Json<CblComicvineOccurrencePage>, IdentityError> {
    let normalized_issue_id = comicvine_issue_id.trim().to_string();
    if normalized_issue_id.is_empty() {
        // Python raises HTTPException(422) with a plain string detail here.
        return Err(
            ApiError::Unprocessable("Comic Vine issue ID must not be blank".to_string()).into(),
        );
    }
    if comicvine_issue_id.chars().count() > MAX_COMICVINE_ID_LENGTH {
        return Err(IdentityError::Validation(vec![too_long(
            "comicvine_issue_id",
            &comicvine_issue_id,
            MAX_COMICVINE_ID_LENGTH,
            "path",
        )]));
    }

    let offset = match parse_int("offset", params.offset.as_deref(), 0, 0, i64::MAX) {
        Ok(offset) => offset,
        Err(errors) => return Err(IdentityError::Validation(errors)),
    };
    if offset != 0 {
        // The shared loader is keyset-only now (#7605). The v1 shape has no
        // continuation token, so a non-zero row offset cannot be honored
        // without scanning the skipped rows; v2 `/cblOccurrences` carries the
        // opaque `page_token` instead.
        return Err(ApiError::Unprocessable(
            "offset paging is retired; use /api/v2/cblOccurrences page_token".to_string(),
        )
        .into());
    }
    let limit = match parse_int(
        "limit",
        params.limit.as_deref(),
        50,
        1,
        MAX_OCCURRENCE_LIMIT,
    ) {
        Ok(limit) => limit,
        Err(errors) => return Err(IdentityError::Validation(errors)),
    };

    let pool = checkout(&state).await?;
    let (page, _next) =
        load_cbl_comicvine_occurrences(&pool, &normalized_issue_id, None, limit).await?;
    Ok(Json(page))
}
