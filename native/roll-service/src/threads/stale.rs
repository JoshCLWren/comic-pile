//! `collection=stale` filtered read for the v2 thread list (#5971).
//!
//! The stale collection reuses the documented bounded page contract, orders by
//! `last_activity_at` (or title), and continues pages with its own stable
//! keyset cursor that binds the search, sort and stale horizon, so a token
//! minted for one filter can never be replayed against another.
//!
//! Membership is the authoritative Option E stale authority
//! ([`crate::reading_eligibility::blocker_free_thread_ids`]): a stale candidate
//! is any active thread the evaluated reading graph holds no authentic blocker
//! for, even one with no next unread issue. The stored `threads.is_blocked`
//! column is never consulted, matching `GET /api/v1/threads/stale` on the same
//! path (#5525 A16/A17).

use axum::Json;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

use super::{bad_request, PageRow, Param, ThreadListResponse};
use crate::{
    auth::VerifiedAccessClaims,
    db, option_inputs, reading_eligibility,
    ApiError, AppState,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StaleCursor {
    sort: String,
    search: String,
    days: i64,
    values: Vec<String>,
}

fn encode_stale_cursor(cursor: &StaleCursor) -> String {
    let mut payload = BTreeMap::new();
    payload.insert("collection", Value::String("stale".to_string()));
    payload.insert("sort", Value::String(cursor.sort.clone()));
    payload.insert("search", Value::String(cursor.search.clone()));
    payload.insert("days", Value::from(cursor.days));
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

pub(crate) fn decode_stale_cursor(
    token: &str,
    sort: &str,
    search: &str,
    days: i64,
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
    let cursor_days = object
        .get("days")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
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
            "Queue page token does not match current search, sort or browse filter",
        ));
    }
    Ok(StaleCursor {
        sort: cursor_sort.to_string(),
        search: cursor_search.to_string(),
        days: cursor_days,
        values,
    })
}

pub(crate) async fn list_stale_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    search: &str,
    sort: &str,
    page_size: i64,
    days: i64,
    cursor: Option<&StaleCursor>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let user = crate::auth::authenticate_claims(state, claims).await?;
    let validated = option_inputs::load_option_inputs_contained(state, user).await?;
    // The evaluated Option E graph is the stale authority; the stored
    // `is_blocked` flag never decides stale membership (#5525 A16/A17).
    let blocker_free: HashSet<i32> = reading_eligibility::blocker_free_thread_ids(&validated)?
        .into_iter()
        .collect();
    let available_ids: Vec<i32> = {
        let mut ids: Vec<i32> = blocker_free.iter().copied().collect();
        ids.sort_unstable();
        ids
    };

    let order_sql = match sort {
        "title" => "t.title, t.id",
        _ => "t.last_activity_at ASC NULLS FIRST, t.id",
    };

    let base_count = 6usize; // $1..$6 used
    let mut params: Vec<Param> = vec![
        Param::Text(claims.username().to_string()),
        Param::Text(claims.jti().to_string()),
        Param::BigInt(claims.expected_epoch()?),
        Param::IntArray(available_ids),
        Param::Int(days as i32),
        Param::Text(search.to_string()),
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
                    vec![Param::Text(title), Param::Int(id)],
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
                        vec![Param::Int(id)],
                    )
                } else {
                    (
                        format!(
                            "AND (t.last_activity_at IS NULL OR t.last_activity_at > (${p1}::text)::timestamptz OR (t.last_activity_at = (${p1}::text)::timestamptz AND t.id > ${p2}::int))"
                        ),
                        vec![Param::Text(last_activity), Param::Int(id)],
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
                               WHERE i.thread_id = t.id AND i.status = 'unread')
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
                     'health', NULL,
                     'maintenance', NULL
                 ) ORDER BY p.page_ord)
                 FROM page p
             ), '[]'::json)
         )::text"
    );
    params.extend(cursor_params);
    params.push(Param::BigInt(page_size + 1));

    let bindings: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
        params.iter().map(Param::as_sql).collect();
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

    // `is_blocked` is derived from the evaluated blocker-free set, never from
    // the stored column; every listed row is blocker-free by construction, so
    // the stored unread counter and next-unread pointer are kept as read.
    let threads = rows
        .into_iter()
        .map(|row| row.into_stale_item(&blocker_free))
        .collect::<Result<Vec<_>, ApiError>>()?;

    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count: 0,
        filtered_count: Some(payload.filtered_count),
    }))
}