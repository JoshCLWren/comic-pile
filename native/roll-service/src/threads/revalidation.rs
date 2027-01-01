//! Validate the collection contract before a conditional response can skip its
//! reader. Keep cursor validation alongside the collection's own decoders.
use super::*;

pub(crate) fn validate(uri: &axum::http::Uri) -> Result<Option<i32>, ApiError> {
    let Query(query) = Query::<ThreadListQuery>::try_from_uri(uri)
        .map_err(|_| unprocessable("Invalid query parameters"))?;
    if query.collection_id.is_some() {
        return Err(unprocessable("collection_id is retired"));
    }
    let collection = query.collection.as_deref().unwrap_or("active");
    if !matches!(collection, "active" | "completed" | "excluded" | "stale") {
        return Err(bad_request(
            "collection must be one of: active, completed, excluded, stale",
        ));
    }
    let sort = query
        .sort
        .as_deref()
        .or(query.order_by.as_deref())
        .unwrap_or(if collection == "active" {
            "position"
        } else {
            "created"
        });
    if !matches!(sort, "position" | "title" | "created") {
        return Err(bad_request("sort must be one of: position, title, created"));
    }
    let sort = if collection != "active" && sort == "position" {
        "created"
    } else {
        sort
    };
    validated_page_size(query.page_size)?;
    if query.search.as_deref().is_some_and(str::is_empty) {
        return Err(unprocessable("search must be at least 1 character"));
    }
    let search = normalize_search(query.search.as_deref());
    // Mirror the handler's tag-filter validation so a conditional read rejects
    // the same malformed or out-of-scope selection (#8277).
    let tags = parse_tag_filter(query.tags.as_deref())?;
    if collection != "active" && !tags.is_empty() {
        return Err(unprocessable(
            "The tags filter applies to the active queue only",
        ));
    }
    let cursor = query
        .page_token
        .as_deref()
        .filter(|token| !token.is_empty());
    if collection == "stale" {
        let days = crate::thread_lifecycle::validate_stale_days(
            query
                .days
                .unwrap_or(crate::thread_lifecycle::DEFAULT_STALE_DAYS),
        )?;
        if let Some(cursor) = cursor {
            decode_stale_cursor(cursor, sort, &search, days)?;
        }
        return Ok(Some(days));
    }
    let browse = if collection == "active" {
        QueueBrowseFilter::parse(query.browse.as_deref())?
    } else {
        QueueBrowseFilter::All
    };
    if let Some(cursor) = cursor {
        decode_cursor(cursor, sort, &search, browse, &tags)?;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditional_reads_validate_every_collection_and_cursor_contract() {
        for query in [
            "",
            "sort=title&search=Saga",
            "collection=completed",
            "collection=excluded",
            // The tag filter validates and stays in scope for the active queue.
            "tags=3",
            "tags=3,7&browse=unmapped",
            "tags=",
        ] {
            let uri = format!("/api/v2/threads?{query}").parse().unwrap();
            assert_eq!(validate(&uri).unwrap(), None, "{query}");
        }
        let uri = "/api/v2/threads?collection=stale&days=7".parse().unwrap();
        assert_eq!(validate(&uri).unwrap(), Some(7));
        for query in [
            "collection=bad",
            "sort=bad",
            "page_size=0",
            "page_size=abc",
            "search=",
            "browse=bad",
            "tags=abc",
            "collection=completed&tags=3",
            "collection=excluded&tags=3",
            "collection=stale&tags=3",
            "page_token=bad",
            "collection=completed&page_token=bad",
            "collection=excluded&page_token=bad",
            "collection=stale&days=0",
            "collection=stale&page_token=bad",
            "collection_id=1",
        ] {
            let uri = format!("/api/v2/threads?{query}").parse().unwrap();
            assert!(validate(&uri).is_err(), "{query}");
        }
    }
}
