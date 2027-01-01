pub(crate) async fn list_completed_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    search: &str,
    sort: &str,
    page_size: i64,
    cursor: Option<&QueueCursor>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let (auth, active_count, filtered_count, excluded_count, _list_names, rows) = query_page(
        state,
        claims,
        None,
        None,
        search,
        sort,
        page_size,
        cursor,
        "completed",
        QueueBrowseFilter::All,
        &[],
    )
    .await?;
    validate_auth(claims, &auth)?;
    let mut rows = rows;
    let next_page_token = if rows.len() > page_size as usize {
        rows.truncate(page_size as usize);
        rows.last().map(|last| {
            encode_cursor(&QueueCursor {
                sort: sort.to_string(),
                search: search.to_string(),
                browse: QueueBrowseFilter::All,
                tags: Vec::new(),
                values: match sort {
                    "title" => vec![last.title.clone(), last.id.to_string()],
                    _ => vec![
                        last.created_at
                            .strip_suffix('Z')
                            .map(|value| format!("{value}+00:00"))
                            .unwrap_or_else(|| last.created_at.clone()),
                        last.id.to_string(),
                    ],
                },
            })
        })
    } else {
        None
    };
    let threads = rows
        .into_iter()
        .map(|row| row.into_item(None))
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count,
        filtered_count: Some(filtered_count),
        excluded_count: Some(excluded_count),
    }))
}