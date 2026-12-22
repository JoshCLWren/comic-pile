//! Filtered `GET /api/v2/threads` collection pages (#5971).
//!
//! The active queue page, its cursor and the evaluated eligibility projection
//! stay in [`super`]. This module owns the additional bounded page readers
//! selected by `collection=completed|excluded|stale`:
//!
//! * completed and stale pages reuse the shared, owner-scoped page SQL with a
//!   stable keyset cursor;
//! * the stale page filters on the canonical Option E eligible candidate set
//!   from the reading evaluator, never the stored `is_blocked` column, and uses
//!   a stale-specific opaque cursor that binds the search, sort and horizon.
//!
//! Excluded pages are intentionally not duplicated here: they are served by
//! [`super::list_excluded_page`], the same helper behind the
//! authoritative v1/v2 queue-exclusion resource surface, so excluded thread
//! enumeration and bulk-exclusion provenance have one definition.

use axum::Json;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

use super::{
    encode_cursor, query_page, validate_auth, ListName, PageRow, QueueCursor,
    QueueExclusionGroupRef, ReadingProjection, ThreadListItem, ThreadListResponse,
};
use crate::{
    auth::VerifiedAccessClaims, db, option_inputs, threads_maintenance::QueueBrowseFilter,
    ApiError, AppState,
};

fn bad_request(detail: &str) -> ApiError {
    ApiError::BadRequest(detail.to_string())
}

/// Attach bulk exclusion provenance to excluded thread list items in one query.
pub(crate) async fn attach_queue_exclusion_groups(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    threads: &mut [ThreadListItem],
) -> Result<(), ApiError> {
    if threads.is_empty() {
        return Ok(());
    }
    let ids: Vec<i32> = threads.iter().map(|thread| thread.id).collect();
    let connection = db::checkout(state).await?;
    let user_id: i32 = connection
        .query_one(
            "SELECT id FROM users WHERE username = $1",
            &[&claims.username()],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let rows = connection
        .query(
            "SELECT t.id, g.id, g.source_kind, g.source_id, g.source_name \
             FROM threads t \
             JOIN queue_exclusion_groups g ON g.id = t.queue_exclusion_group_id \
             WHERE t.user_id = $1 AND t.id = ANY($2::int[]) AND t.status = 'excluded'",
            &[&user_id, &ids],
        )
        .await
        .map_err(db::query_error)?;
    drop(connection);
    let mut groups = std::collections::HashMap::with_capacity(rows.len());
    for row in rows {
        groups.insert(
            row.get::<_, i32>(0),
            QueueExclusionGroupRef {
                id: row.get(1),
                source_kind: row.get(2),
                source_id: row.get(3),
                source_name: row.get(4),
            },
        );
    }
    for thread in threads {
        if let Some(group) = groups.remove(&thread.id) {
            thread.queue_exclusion_group = Some(group);
        }
    }
    Ok(())
}


/// Read one bounded page of the authenticated reader's completed threads.
pub(crate) async fn list_completed_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    search: &str,
    sort: &str,
    page_size: i64,
    cursor: Option<&QueueCursor>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let (auth, _active_count, _filtered_count, _list_names, rows) = query_page(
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
        .map(|row| row.into_item(None, None))
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count: 0,
        filtered_count: None,
    }))
}

/// Opaque continuation cursor for the stale collection.
///
/// The search, sort and validated day horizon are bound into the token so a
/// cursor issued for one stale read cannot be replayed against another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StaleCursor {
    sort: String,
    search: String,
    days: i32,
    values: Vec<String>,
}

fn encode_stale_cursor(cursor: &StaleCursor) -> String {
    let mut payload = BTreeMap::new();
    payload.insert("collection", Value::String("stale".to_string()));
    payload.insert("sort", Value::String(cursor.sort.clone()));
    payload.insert("search", Value::String(cursor.search.clone()));
    payload.insert("days", Value::from(i64::from(cursor.days)));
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

/// Decode and revalidate a stale continuation cursor.
pub(crate) fn decode_stale_cursor(
    token: &str,
    sort: &str,
    search: &str,
    days: i32,
) -> Result<StaleCursor, ApiError> {
    let invalid = || bad_request("Invalid Queue page token");
    let padded = token.trim_end_matches('=');
    let raw = URL_SAFE_NO_PAD.decode(padded).map_err(|_| invalid())?;
    let payload: Value = serde_json::from_slice(&raw).map_err(|_| invalid())?;
    let object = payload.as_object().ok_or_else(invalid)?;
    if object.get("collection").and_then(Value::as_str) != Some("stale") {
        return Err(invalid());
    }
    let cursor_sort = object
        .get("sort")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let cursor_search = object
        .get("search")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let raw_days = object
        .get("days")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let cursor_days = i32::try_from(raw_days).map_err(|_| invalid())?;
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
    // stale cursor: (null_marker, last_activity_at_or_empty, id) for created/position,
    // (title, id) for title
    let expected = match cursor_sort {
        "title" => 2,
        _ => 3,
    };
    if values.len() != expected {
        return Err(bad_request("Invalid Queue page token values"));
    }
    if cursor_sort != sort || cursor_search != search || cursor_days != days {
        return Err(bad_request(
            "Queue page token does not match current search, sort or stale horizon",
        ));
    }
    Ok(StaleCursor {
        sort: cursor_sort.to_string(),
        search: cursor_search.to_string(),
        days: cursor_days,
        values,
    })
}

/// Local bind parameters for the stale page statement.
enum StaleParam {
    Text(String),
    Int(i32),
    BigInt(i64),
    IntArray(Vec<i32>),
}

impl StaleParam {
    fn as_sql(&self) -> &(dyn tokio_postgres::types::ToSql + Sync) {
        match self {
            StaleParam::Text(value) => value,
            StaleParam::Int(value) => value,
            StaleParam::BigInt(value) => value,
            StaleParam::IntArray(value) => value,
        }
    }
}

/// Read one bounded page of stale, eligible threads using a stable keyset cursor.
pub(crate) async fn list_stale_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    search: &str,
    sort: &str,
    page_size: i64,
    days: i32,
    cursor: Option<&StaleCursor>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let user = crate::auth::authenticate_claims(state, claims).await?;
    let validated = option_inputs::load_option_inputs_contained(state, user).await?;
    let projection = ReadingProjection::build(&validated)?;
    let mut available_ids: Vec<i32> = projection.candidates.iter().copied().collect();
    available_ids.sort_unstable();

    let order_sql = match sort {
        "title" => "t.title, t.id",
        _ => "t.last_activity_at ASC NULLS FIRST, t.id",
    };

    let base_count = 6usize; // $1..$6 used
    let mut params: Vec<StaleParam> = vec![
        StaleParam::Text(claims.username().to_string()),
        StaleParam::Text(claims.jti().to_string()),
        StaleParam::BigInt(claims.expected_epoch()?),
        StaleParam::IntArray(available_ids),
        StaleParam::Int(days),
        StaleParam::Text(search.to_string()),
    ];
    let (cursor_sql, cursor_params) = match cursor {
        None => (String::new(), Vec::new()),
        Some(c) => match sort {
            "title" => {
                let title = c.values[0].clone();
                let id: i32 = c.values[1].parse().unwrap_or(0);
                let p1 = base_count + 1;
                let p2 = base_count + 2;
                (
                    format!("AND (t.title, t.id) > (${p1}::text, ${p2}::int)"),
                    vec![StaleParam::Text(title), StaleParam::Int(id)],
                )
            }
            _ => {
                let is_null_bucket = c.values[0] == "1";
                let last_activity = c.values[1].clone();
                let id: i32 = c.values[2].parse().unwrap_or(0);
                let p1 = base_count + 1;
                let p2 = base_count + 2;
                if is_null_bucket {
                    (
                        format!(
                            "AND ((t.last_activity_at IS NULL AND t.id > ${p1}::int) OR t.last_activity_at IS NOT NULL)"
                        ),
                        vec![StaleParam::Int(id)],
                    )
                } else {
                    // NULL activity rows sort before every non-NULL row and are
                    // already consumed before a non-NULL cursor is issued, so
                    // they must never be emitted again on a later page.
                    (
                        format!(
                            "AND (t.last_activity_at > (${p1}::text)::timestamptz OR (t.last_activity_at = (${p1}::text)::timestamptz AND t.id > ${p2}::int))"
                        ),
                        vec![StaleParam::Text(last_activity), StaleParam::Int(id)],
                    )
                }
            }
        },
    };
    let limit_idx = base_count + cursor_params.len() + 1;
    let sql = format!(
        "WITH auth AS (
             SELECT u.id AS user_id
             FROM users u
             WHERE u.username = $1
               AND COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0) <= $3
               AND NOT EXISTS (SELECT 1 FROM revoked_tokens r WHERE r.jti = $2)
         ),
         me AS (SELECT user_id FROM auth),
         eligible AS (
             SELECT t.id
             FROM threads t
             JOIN me ON t.user_id = me.user_id
             WHERE t.status = 'active'
               AND t.id = ANY($4::int[])
               AND (t.last_activity_at < NOW() - make_interval(days => $5::int)
                    OR t.last_activity_at IS NULL)
               AND ($6 = '' OR t.title ILIKE '%' || $6 || '%')
         ),
         page AS (
             SELECT t.id, t.next_unread_issue_id, t.title, t.queue_position, t.status,
                    t.last_activity_at, t.is_blocked, t.total_issues, t.notes, t.created_at,
                    t.manual_creator_credits,
                    row_number() OVER (ORDER BY {order_sql})::int AS page_ord,
                    CASE WHEN t.total_issues IS NOT NULL
                         THEN (SELECT count(*)::int FROM issues i
                               WHERE i.thread_id = t.id AND i.status = 'unread'
                                 AND i.merged_into_issue_id IS NULL)
                         ELSE t.issues_remaining END AS issues_remaining,
                    (SELECT i.issue_number FROM issues i WHERE i.id = t.next_unread_issue_id) AS next_issue_number
             FROM threads t
             JOIN eligible e ON e.id = t.id
             WHERE TRUE
               {cursor_sql}
             ORDER BY {order_sql}
             LIMIT ${limit_idx}
         )
         SELECT json_build_object(
             'auth_ok', EXISTS(SELECT 1 FROM auth),
             'filtered_count', (SELECT count(*)::int FROM eligible),
             'rows', COALESCE((
                 SELECT json_agg(json_build_object(
                     'id', p.id,
                     'title', p.title,
                     'issues_remaining', p.issues_remaining,
                     'queue_position', p.queue_position,
                     'stored_position', p.queue_position,
                     'status', p.status,
                     'last_activity_at', CASE WHEN p.last_activity_at IS NULL THEN NULL
                        WHEN date_trunc('second', p.last_activity_at) = p.last_activity_at
                        THEN to_char(p.last_activity_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
                        ELSE to_char(p.last_activity_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END,
                     'is_blocked', p.is_blocked,
                     'total_issues', p.total_issues,
                     'next_issue_number', p.next_issue_number,
                     'series_cover_image_url', NULL,
                     'notes', p.notes,
                     'created_at', CASE WHEN date_trunc('second', p.created_at) = p.created_at
                        THEN to_char(p.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
                        ELSE to_char(p.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END,
                     'manual_creator_credits', p.manual_creator_credits,
                     'tags', '[]'::json,
                     'series_documents', '[]'::json,
                     'series_publication', NULL,
                     'health', NULL,
                     'maintenance', NULL
                 ) ORDER BY p.page_ord)
                 FROM page p
             ), '[]'::json)
         )::text"
    );
    params.extend(cursor_params);
    params.push(StaleParam::BigInt(page_size + 1));

    let bindings: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
        params.iter().map(StaleParam::as_sql).collect();
    let connection = db::checkout(state).await?;
    let row = connection
        .query_one(&sql, &bindings)
        .await
        .map_err(db::query_error)?;
    let payload: String = row.try_get(0).map_err(db::query_error)?;
    #[derive(Deserialize)]
    struct StalePayload {
        auth_ok: bool,
        filtered_count: i32,
        rows: Vec<PageRow>,
    }
    let payload: StalePayload = serde_json::from_str(&payload)
        .map_err(|_| ApiError::Internal("Internal Server Error".to_string()))?;
    if !payload.auth_ok {
        return Err(ApiError::Unauthorized("User not found".to_string()));
    }

    let mut rows = payload.rows;
    let next_page_token = if rows.len() > page_size as usize {
        rows.truncate(page_size as usize);
        rows.last().map(|last| {
            let values = match sort {
                "title" => vec![last.title.clone(), last.id.to_string()],
                _ => vec![
                    if last.last_activity_at.is_none() {
                        "1".into()
                    } else {
                        "0".into()
                    },
                    last.last_activity_at
                        .clone()
                        .unwrap_or_default()
                        .strip_suffix('Z')
                        .map(|v| format!("{v}+00:00"))
                        .unwrap_or_default(),
                    last.id.to_string(),
                ],
            };
            encode_stale_cursor(&StaleCursor {
                sort: sort.to_string(),
                search: search.to_string(),
                days,
                values,
            })
        })
    } else {
        None
    };

    let list_names: Vec<ListName> = Vec::new();
    let reasons = projection.reasons(&list_names);
    let threads = rows
        .into_iter()
        .map(|row| row.into_item(Some(&projection), Some(&reasons)))
        .collect::<Result<Vec<_>, ApiError>>()?;

    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count: 0,
        filtered_count: Some(payload.filtered_count),
    }))
}
