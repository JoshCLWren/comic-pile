//! Queue page cursor encode/decode, including the #8277 tag-filter context.
//!
//! The cursor binds the current search, sort, browse filter and effective-tag
//! selection, so a page token can never be continued under a different filter
//! (#8277). Tokens issued before the tag filter carry no `tags` key and stay
//! valid only while no tag filter is applied.

use super::{bad_request, QueueCursor};
use crate::{ApiError, threads_maintenance::QueueBrowseFilter};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) fn encode_cursor(cursor: &QueueCursor) -> String {
    let mut payload = BTreeMap::new();
    payload.insert("sort", Value::String(cursor.sort.clone()));
    payload.insert("search", Value::String(cursor.search.clone()));
    payload.insert("browse", Value::String(cursor.browse.as_str().to_string()));
    payload.insert(
        "tags",
        Value::Array(
            cursor
                .tags
                .iter()
                .map(|tag_id| Value::from(i64::from(*tag_id)))
                .collect(),
        ),
    );
    payload.insert(
        "values",
        Value::Array(
            cursor
                .values
                .iter()
                .map(|value| Value::String(value.clone()))
                .collect(),
        ),
    );
    #[allow(clippy::expect_used)]
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).expect("serializable cursor"))
}

pub(crate) fn decode_cursor(
    token: &str,
    sort: &str,
    search: &str,
    browse: QueueBrowseFilter,
    tags: &[i32],
) -> Result<QueueCursor, ApiError> {
    let invalid = || bad_request("Invalid Queue page token");
    let padded = token.trim_end_matches('=');
    let raw = URL_SAFE_NO_PAD.decode(padded).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        invalid()
    })?;
    let payload: Value = serde_json::from_slice(&raw).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        invalid()
    })?;
    let Some(object) = payload.as_object() else {
        return Err(invalid());
    };
    let cursor_sort = object
        .get("sort")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let cursor_search = object
        .get("search")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let cursor_browse = QueueBrowseFilter::parse(object.get("browse").and_then(Value::as_str))
        .map_err(|_| invalid())?;
    // Tokens issued before the tag filter carry no `tags` key. They stay valid
    // only while no tag filter is applied, so a chain can never silently
    // continue under a selection it was not issued with (#8277).
    let cursor_tags: Vec<i32> = match object.get("tags") {
        None => {
            if !tags.is_empty() {
                return Err(bad_request(
                    "Queue page token does not match current search, sort, browse or tag filter",
                ));
            }
            Vec::new()
        }
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_i64()
                    .and_then(|id| i32::try_from(id).ok())
                    .ok_or_else(invalid)
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err(invalid()),
    };
    let raw_values = object
        .get("values")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if !matches!(cursor_sort, "position" | "title" | "created") {
        return Err(bad_request("Invalid Queue page token sort"));
    }
    let values: Option<Vec<String>> = raw_values
        .iter()
        .map(|value| value.as_str().map(str::to_owned))
        .collect();
    let values = values.ok_or_else(|| bad_request("Invalid Queue page token values"))?;
    let expected = match cursor_sort {
        "position" => 3,
        _ => 2,
    };
    if values.len() != expected
        || (cursor_sort == "position" && !matches!(values[0].as_str(), "0" | "1"))
    {
        return Err(bad_request("Invalid Queue page token values"));
    }
    if cursor_sort != sort
        || cursor_search != search
        || cursor_browse != browse
        || cursor_tags != tags
    {
        return Err(bad_request(
            "Queue page token does not match current search, sort, browse or tag filter",
        ));
    }
    Ok(QueueCursor {
        sort: cursor_sort.to_string(),
        search: cursor_search.to_string(),
        browse: cursor_browse,
        tags: cursor_tags,
        values,
    })
}

#[cfg(test)]
mod tests {
    use super::{decode_cursor, encode_cursor};
    use crate::threads::QueueCursor;
    use crate::threads_maintenance::QueueBrowseFilter;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use serde_json::{json, Value};

    #[test]
    fn cursor_round_trip_binds_search_sort_and_tag_filter() {
        let cursor = QueueCursor {
            sort: "position".to_string(),
            search: "saga".to_string(),
            browse: QueueBrowseFilter::Unmapped,
            tags: vec![3, 7],
            values: vec!["0".into(), "4".into(), "7".into()],
        };
        let token = encode_cursor(&cursor);
        assert_eq!(
            decode_cursor(&token, "position", "saga", QueueBrowseFilter::Unmapped, &[3, 7])
                .expect("valid cursor"),
            cursor
        );
        assert_eq!(
            decode_cursor(&token, "title", "saga", QueueBrowseFilter::Unmapped, &[3, 7])
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort, browse or tag filter"
        );
        assert_eq!(
            decode_cursor(&token, "position", "saga", QueueBrowseFilter::All, &[3, 7])
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort, browse or tag filter"
        );
        // A different tag selection cannot continue the same chain (#8277).
        assert_eq!(
            decode_cursor(&token, "position", "saga", QueueBrowseFilter::Unmapped, &[3])
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort, browse or tag filter"
        );
        assert_eq!(
            decode_cursor(&token, "position", "saga", QueueBrowseFilter::Unmapped, &[])
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort, browse or tag filter"
        );
    }

    #[test]
    fn cursor_tag_context_stays_backward_compatible_for_unfiltered_tokens() {
        // Tokens issued before the tag filter carry no `tags` key. They remain
        // valid only while no tag filter is applied.
        let token = URL_SAFE_NO_PAD
            .encode(br#"{"search":"","sort":"position","browse":"all","values":["0","4","7"]}"#);
        assert_eq!(
            decode_cursor(&token, "position", "", QueueBrowseFilter::All, &[])
                .expect("legacy token without a tag filter"),
            QueueCursor {
                sort: "position".to_string(),
                search: String::new(),
                browse: QueueBrowseFilter::All,
                tags: Vec::new(),
                values: vec!["0".into(), "4".into(), "7".into()],
            }
        );
        assert_eq!(
            decode_cursor(&token, "position", "", QueueBrowseFilter::All, &[3])
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort, browse or tag filter"
        );
        // A current token always carries its selection, even when empty.
        let cursor = QueueCursor {
            sort: "position".to_string(),
            search: String::new(),
            browse: QueueBrowseFilter::All,
            tags: Vec::new(),
            values: vec!["0".into(), "4".into(), "7".into()],
        };
        let encoded = encode_cursor(&cursor);
        let payload: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(encoded.trim_end_matches('=')).unwrap())
                .unwrap();
        assert_eq!(payload["tags"], json!([]));
    }

    #[test]
    fn cursor_rejects_malformed_values() {
        let token =
            URL_SAFE_NO_PAD.encode(br#"{"search":"","sort":"position","values":["2","1","2"]}"#);
        assert_eq!(
            decode_cursor(&token, "position", "", QueueBrowseFilter::All, &[])
                .unwrap_err()
                .detail(),
            "Invalid Queue page token values"
        );
        assert_eq!(
            decode_cursor("not-base64", "position", "", QueueBrowseFilter::All, &[])
                .unwrap_err()
                .detail(),
            "Invalid Queue page token"
        );
    }
}
