//! Owner-scoped tag vocabulary, assignments and effective-tag inheritance.
//!
//! Rust replacement for the Python `/api/v2/tags*` routes. The HTTP method
//! and exact path are preserved; only the implementation moves.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use utoipa_axum::router::OpenApiRouter;

mod types;
pub use types::*;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn bad_request(detail: &str) -> ApiError {
    ApiError::BadRequest(detail.to_string())
}
fn not_found(detail: &str) -> ApiError {
    ApiError::NotFound(detail.to_string())
}
fn forbidden(detail: &str) -> ApiError {
    ApiError::Forbidden(detail.to_string())
}
fn conflict(detail: &str) -> ApiError {
    ApiError::Conflict(detail.to_string())
}

fn normalize_tag_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

const PALETTE: &[(&str, &str)] = &[
    ("red", "#DC2626"),
    ("orange", "#F97316"),
    ("amber", "#F59E0B"),
    ("yellow", "#EAB308"),
    ("lime", "#84CC16"),
    ("green", "#22C55E"),
    ("emerald", "#10B981"),
    ("teal", "#14B8A6"),
    ("cyan", "#06B6D4"),
    ("sky", "#0EA5E9"),
    ("blue", "#3B82F6"),
    ("indigo", "#6366F1"),
    ("violet", "#8B5CF6"),
    ("purple", "#A855F7"),
    ("fuchsia", "#D946EF"),
    ("pink", "#EC4899"),
    ("rose", "#F43F5E"),
    ("crimson", "#B91C1C"),
    ("burgundy", "#7F1D1D"),
    ("maroon", "#78350F"),
    ("brown", "#92400E"),
    ("gold", "#D97706"),
    ("bronze", "#B45309"),
    ("khaki", "#A16207"),
    ("olive", "#65A30D"),
    ("forest", "#15803D"),
    ("mint", "#34D399"),
    ("ice", "#22D3EE"),
    ("cobalt", "#2563EB"),
    ("royal", "#4F46E5"),
    ("violet-deep", "#7C3AED"),
    ("magenta", "#E879F9"),
];

fn validate_color(color: &str) -> Result<(String, String), ApiError> {
    let normalized = color.trim().to_lowercase();
    if normalized.is_empty() {
        return Err(bad_request("Tag color cannot be empty"));
    }
    for (name, hex) in PALETTE {
        if *name == normalized {
            return Ok((normalized, hex.to_string()));
        }
    }
    if normalized.starts_with('#') && normalized.len() == 7 {
        for (name, hex) in PALETTE {
            if hex.to_lowercase() == normalized {
                return Ok((name.to_string(), hex.to_string()));
            }
        }
    }
    Err(bad_request(&format!(
        "Color '{color}' is not in the fixed tag color palette"
    )))
}

fn levenshtein(a: &str, b: &str) -> usize {
    if a.len() < b.len() {
        return levenshtein(b, a);
    }
    if b.is_empty() {
        return a.chars().count();
    }
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b_chars.iter().enumerate() {
            let ins = prev[j + 1] + 1;
            let del = cur[j] + 1;
            let sub = prev[j] + usize::from(ca != *cb);
            cur.push(ins.min(del).min(sub));
        }
        prev = cur;
    }
    prev[b_chars.len()]
}

async fn is_admin_conn(conn: &deadpool_postgres::Object, user_id: i32) -> Result<bool, ApiError> {
    let row = conn
        .query_opt("SELECT is_admin FROM users WHERE id = $1", &[&user_id])
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|r| r.get::<_, bool>(0)).unwrap_or(false))
}

fn row_to_tag(row: &tokio_postgres::Row) -> Tag {
    Tag {
        id: row.get(0),
        name: row.get(1),
        normalized_name: row.get(2),
        scope: row.get(3),
        owner_user_id: row.get(4),
        color: row.get(5),
        created_at: row.get(6),
        updated_at: row.get(7),
    }
}

const TAG_SELECT: &str = "SELECT id, name, normalized_name, scope, owner_user_id, color, created_at::text, updated_at::text FROM tags";

async fn load_tag_conn(
    conn: &deadpool_postgres::Object,
    tag_id: i32,
) -> Result<Option<Tag>, ApiError> {
    let row = conn
        .query_opt(&format!("{TAG_SELECT} WHERE id = $1"), &[&tag_id])
        .await
        .map_err(db::query_error)?;
    Ok(row.as_ref().map(row_to_tag))
}

// target validation
async fn validate_target_conn(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    target_type: &str,
    target_id: i32,
    enforce_ownership: bool,
) -> Result<(), ApiError> {
    match target_type {
        "Issue" => {
            let sql = if enforce_ownership {
                "SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE i.id=$1 AND t.user_id=$2"
            } else {
                "SELECT i.id FROM issues i WHERE i.id=$1"
            };
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = if enforce_ownership {
                vec![&target_id, &user_id]
            } else {
                vec![&target_id]
            };
            let row = conn
                .query_opt(sql, &params)
                .await
                .map_err(db::query_error)?;
            if row.is_none() {
                return Err(not_found(&format!(
                    "Issue with id {target_id} does not exist"
                )));
            }
        }
        "Thread" => {
            let sql = if enforce_ownership {
                "SELECT id FROM threads WHERE id=$1 AND user_id=$2"
            } else {
                "SELECT id FROM threads WHERE id=$1"
            };
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = if enforce_ownership {
                vec![&target_id, &user_id]
            } else {
                vec![&target_id]
            };
            let row = conn
                .query_opt(sql, &params)
                .await
                .map_err(db::query_error)?;
            if row.is_none() {
                return Err(not_found(&format!(
                    "Thread with id {target_id} does not exist"
                )));
            }
        }
        "ReadingList" => {
            let sql = if enforce_ownership {
                "SELECT id FROM custom_cbl_lists WHERE id=$1 AND user_id=$2"
            } else {
                "SELECT id FROM custom_cbl_lists WHERE id=$1"
            };
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = if enforce_ownership {
                vec![&target_id, &user_id]
            } else {
                vec![&target_id]
            };
            let row = conn
                .query_opt(sql, &params)
                .await
                .map_err(db::query_error)?;
            if row.is_none() {
                return Err(not_found(&format!(
                    "ReadingList with id {target_id} does not exist"
                )));
            }
        }
        "ContinuityPlan" => {
            let sql = if enforce_ownership {
                "SELECT id FROM continuity_plans WHERE id=$1 AND user_id=$2"
            } else {
                "SELECT id FROM continuity_plans WHERE id=$1"
            };
            let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = if enforce_ownership {
                vec![&target_id, &user_id]
            } else {
                vec![&target_id]
            };
            let row = conn
                .query_opt(sql, &params)
                .await
                .map_err(db::query_error)?;
            if row.is_none() {
                return Err(not_found(&format!(
                    "ContinuityPlan with id {target_id} does not exist"
                )));
            }
        }
        _ => {
            return Err(bad_request(&format!(
                "Unsupported target type '{target_type}'. Supported types: Issue, Thread, ReadingList, ContinuityPlan"
            )))
        }
    }
    Ok(())
}

async fn validate_target_tx(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    target_type: &str,
    target_id: i32,
    enforce_ownership: bool,
) -> Result<(), ApiError> {
    // reuse by delegating with manual (duplicate minimal)
    match target_type {
        "Issue" => {
            let sql = if enforce_ownership {
                "SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE i.id=$1 AND t.user_id=$2"
            } else {
                "SELECT i.id FROM issues i WHERE i.id=$1"
            };
            let row = if enforce_ownership {
                tx.query_opt(sql, &[&target_id, &user_id]).await
            } else {
                tx.query_opt(sql, &[&target_id]).await
            }
            .map_err(db::query_error)?;
            if row.is_none() {
                return Err(not_found(&format!(
                    "Issue with id {target_id} does not exist"
                )));
            }
        }
        "Thread" => {
            let sql = if enforce_ownership {
                "SELECT id FROM threads WHERE id=$1 AND user_id=$2"
            } else {
                "SELECT id FROM threads WHERE id=$1"
            };
            let row = if enforce_ownership {
                tx.query_opt(sql, &[&target_id, &user_id]).await
            } else {
                tx.query_opt(sql, &[&target_id]).await
            }
            .map_err(db::query_error)?;
            if row.is_none() {
                return Err(not_found(&format!(
                    "Thread with id {target_id} does not exist"
                )));
            }
        }
        "ReadingList" => {
            let sql = if enforce_ownership {
                "SELECT id FROM custom_cbl_lists WHERE id=$1 AND user_id=$2"
            } else {
                "SELECT id FROM custom_cbl_lists WHERE id=$1"
            };
            let row = if enforce_ownership {
                tx.query_opt(sql, &[&target_id, &user_id]).await
            } else {
                tx.query_opt(sql, &[&target_id]).await
            }
            .map_err(db::query_error)?;
            if row.is_none() {
                return Err(not_found(&format!(
                    "ReadingList with id {target_id} does not exist"
                )));
            }
        }
        "ContinuityPlan" => {
            let sql = if enforce_ownership {
                "SELECT id FROM continuity_plans WHERE id=$1 AND user_id=$2"
            } else {
                "SELECT id FROM continuity_plans WHERE id=$1"
            };
            let row = if enforce_ownership {
                tx.query_opt(sql, &[&target_id, &user_id]).await
            } else {
                tx.query_opt(sql, &[&target_id]).await
            }
            .map_err(db::query_error)?;
            if row.is_none() {
                return Err(not_found(&format!(
                    "ContinuityPlan with id {target_id} does not exist"
                )));
            }
        }
        _ => {
            return Err(bad_request(&format!(
                "Unsupported target type '{target_type}'. Supported types: Issue, Thread, ReadingList, ContinuityPlan"
            )))
        }
    }
    Ok(())
}

// visible assignments
async fn visible_assignments_conn(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    targets: &[(String, i32)],
) -> Result<Vec<(Tag, String, i32)>, ApiError> {
    if targets.is_empty() {
        return Ok(vec![]);
    }
    // build where
    let mut params: Vec<Box<dyn tokio_postgres::types::ToSql + Send + Sync>> = Vec::new();
    // We'll use positional params: first user_id? We'll put user_id last maybe. Simpler: params for targets then user_id.
    let mut idx = 1;
    // target conditions
    let mut cond_strs: Vec<String> = Vec::new();
    for (tt, tid) in targets {
        cond_strs.push(format!(
            "(a.target_type = ${} AND a.target_id = ${})",
            idx,
            idx + 1
        ));
        params.push(Box::new(tt.clone()));
        params.push(Box::new(*tid));
        idx += 2;
    }
    let user_param = idx;
    params.push(Box::new(user_id));
    let sql = format!(
        "SELECT t.id, t.name, t.normalized_name, t.scope, t.owner_user_id, t.color, t.created_at::text, t.updated_at::text, a.target_type, a.target_id
         FROM tag_assignments a JOIN tags t ON t.id = a.tag_id
         WHERE ({}) AND (t.scope = 'global' OR t.owner_user_id = ${})
         ORDER BY t.scope DESC, t.normalized_name, a.target_type",
        cond_strs.join(" OR "),
        user_param
    );
    let param_refs: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = params
        .iter()
        .map(|p| p.as_ref() as &(dyn tokio_postgres::types::ToSql + Sync))
        .collect();
    let rows = conn
        .query(&sql, &param_refs)
        .await
        .map_err(db::query_error)?;
    let mut out = Vec::new();
    for row in rows {
        let tag = Tag {
            id: row.get(0),
            name: row.get(1),
            normalized_name: row.get(2),
            scope: row.get(3),
            owner_user_id: row.get(4),
            color: row.get(5),
            created_at: row.get(6),
            updated_at: row.get(7),
        };
        let tt: String = row.get(8);
        let tid: i32 = row.get(9);
        out.push((tag, tt, tid));
    }
    Ok(out)
}

// Reading List membership for tag inheritance (#6509).
//
// A tag assigned to a canonical Reading List is inherited by every issue in
// that list's entries. Ownership of the list is enforced, so one reader's
// list existence never leaks through an inheritance source. Legacy
// `ContinuityPlan` assignments are historical rows only: they are not an
// inheritance path, because adoption and release sync no longer write the
// legacy Plan snapshot or bridge tables those assignments resolved through.

/// `(issue_id, list_id, list_name)` for every viewer-owned Reading List
/// containing any of `issue_placeholders` (positional `$1..$n`), with the
/// viewer id at `${user_param}`.
fn list_membership_select(issue_placeholders: &str, user_param: usize) -> String {
    format!(
        "SELECT e.issue_id, l.id, l.name \
         FROM custom_cbl_lists l \
         JOIN custom_cbl_entries e ON e.list_id = l.id \
         WHERE e.issue_id IN ({issue_placeholders}) AND l.user_id = ${user_param} \
         ORDER BY 2, 1"
    )
}

/// Single-issue variant of [`list_membership_select`] with `$1` = issue id and
/// `$2` = viewer id, returning `(list_id, list_name)`.
fn list_membership_select_one() -> &'static str {
    "SELECT l.id, l.name \
     FROM custom_cbl_lists l \
     JOIN custom_cbl_entries e ON e.list_id = l.id \
     WHERE e.issue_id = $1 AND l.user_id = $2 \
     ORDER BY 1"
}

// combine
fn combine_assignments(
    self_type: &str,
    self_id: i32,
    pairs: Vec<(Tag, String, i32, String)>,
) -> EffectiveTagsResponse {
    // by tag id
    let mut by_id: BTreeMap<i32, EffectiveTag> = BTreeMap::new();
    let mut order: Vec<i32> = Vec::new();
    for (tag, source_type, source_id, display_name) in pairs {
        if let std::collections::btree_map::Entry::Vacant(e) = by_id.entry(tag.id) {
            e.insert(EffectiveTag {
                tag: tag.clone(),
                direct: false,
                sources: vec![],
            });
            order.push(tag.id);
        }
        if let Some(entry) = by_id.get_mut(&tag.id) {
            if source_type == self_type && source_id == self_id {
                entry.direct = true;
            }
            entry.sources.push(InheritanceSource {
                target_type: source_type,
                target_id: source_id,
                display_name,
            });
        }
    }
    // Note: by_id moved? We inserted tag before; need tag value. We cloned tag into EffectiveTag. Good.
    let mut effective = Vec::new();
    for id in &order {
        if let Some(tag) = by_id.remove(id) {
            effective.push(tag);
        }
    }
    // put back? not needed
    let direct_tags: Vec<Tag> = effective
        .iter()
        .filter(|e| e.direct)
        .map(|e| e.tag.clone())
        .collect();
    // But effective moved? We need effective for response. We built effective Vec. Good.
    // However direct_tags references effective before move? We collected already. Good.
    EffectiveTagsResponse {
        target_type: self_type.to_string(),
        target_id: self_id,
        direct_tags,
        effective_tags: effective,
    }
}

// near matches
async fn find_near_global_tags(
    conn: &deadpool_postgres::Object,
    normalized: &str,
) -> Result<Vec<Tag>, ApiError> {
    let rows = conn
        .query(
            &format!("{TAG_SELECT} WHERE scope = 'global' ORDER BY normalized_name"),
            &[],
        )
        .await
        .map_err(db::query_error)?;
    let globals: Vec<Tag> = rows.iter().map(row_to_tag).collect();
    let mut matches: Vec<(usize, Tag)> = Vec::new();
    for tag in globals {
        let dist = levenshtein(normalized, &tag.normalized_name);
        if dist <= 2 {
            matches.push((dist, tag));
            continue;
        }
        if normalized.contains(&tag.normalized_name) || tag.normalized_name.contains(normalized) {
            matches.push((dist, tag));
        }
    }
    matches.sort_by_key(|m| m.0);
    Ok(matches.into_iter().take(8).map(|m| m.1).collect())
}

// user_is_admin helper alias already.

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

/// List the tags visible to the reader.
#[utoipa::path(
    get,
    path = "/api/v2/tags",
    tag = "tags",
    operation_id = "list_tags",
    params(ListQuery),
    responses(
        (status = 200, description = "Visible tags", body = TagListResponse),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn list_tags(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(q): Query<ListQuery>,
) -> Result<Json<TagListResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let user_id = user.id();
    let normalized_search = q
        .search
        .as_deref()
        .map(normalize_tag_name)
        .unwrap_or_default();
    let sql = if normalized_search.is_empty() {
        format!(
            "{TAG_SELECT} WHERE (scope = 'global' OR owner_user_id = $1) ORDER BY scope DESC, normalized_name"
        )
    } else {
        format!(
            "{TAG_SELECT} WHERE (scope = 'global' OR owner_user_id = $1) AND normalized_name LIKE '%' || $2 || '%' ORDER BY scope DESC, normalized_name"
        )
    };
    let rows = if normalized_search.is_empty() {
        conn.query(&sql, &[&user_id]).await
    } else {
        conn.query(&sql, &[&user_id, &normalized_search]).await
    }
    .map_err(db::query_error)?;
    let tags = rows.iter().map(row_to_tag).collect();
    Ok(Json(TagListResponse { tags }))
}

/// Read one visible tag.
#[utoipa::path(
    get,
    path = "/api/v2/tags/{tag_id}",
    tag = "tags",
    operation_id = "get_tag",
    params(("tag_id" = i32, Path, description = "Tag id")),
    responses(
        (status = 200, description = "The tag", body = Tag),
        (status = 400, description = "Path id is not an integer (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_tag(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(tag_id): Path<i32>,
) -> Result<Json<Tag>, ApiError> {
    let conn = db::checkout(&state).await?;
    let tag = load_tag_conn(&conn, tag_id).await?;
    let tag = match tag {
        Some(t) => t,
        None => return Err(not_found(&format!("Tag {tag_id} does not exist"))),
    };
    if tag.scope == "private" && tag.owner_user_id != Some(user.id()) {
        return Err(not_found(&format!("Tag {tag_id} does not exist")));
    }
    Ok(Json(tag))
}

/// Create a tag, or return the existing global tag of that name.
#[utoipa::path(
    post,
    path = "/api/v2/tags",
    tag = "tags",
    operation_id = "create_tag",
    request_body = CreateTagRequest,
    responses(
        (status = 200, description = "Created or redirected tag with near matches", body = CreateTagResponse),
        (status = 400, description = "Rejected value (application/json), or a malformed path id or JSON body (plain text)", content((crate::ErrorBody<'static> = "application/json"), (String = "text/plain"))),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 403, description = "Not allowed to change this tag", body = crate::ErrorBody<'static>),
        (status = 409, description = "Name or assignment already exists", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "JSON body does not match the request schema (plain text)"),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn create_tag(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(req): Json<CreateTagRequest>,
) -> Result<Json<CreateTagResponse>, ApiError> {
    let normalized = normalize_tag_name(&req.name);
    if normalized.is_empty() {
        return Err(bad_request("Tag name cannot be empty"));
    }
    let color_input = if req.color.is_empty() {
        "red".to_string()
    } else {
        req.color.clone()
    };
    let (_, color_hex) = validate_color(&color_input)?;
    let is_admin = {
        let conn = db::checkout(&state).await?;
        is_admin_conn(&conn, user.id()).await?
    };
    let effective_scope = match req.scope.as_str() {
        "global" => {
            if !is_admin {
                return Err(forbidden("Only administrators can create global tags"));
            }
            "global"
        }
        "private" => "private",
        other => return Err(bad_request(&format!("Unknown tag scope '{other}'"))),
    };

    let mut conn = db::checkout(&state).await?;
    // exact global match
    let existing_global = conn
        .query_opt(
            &format!("{TAG_SELECT} WHERE normalized_name = $1 AND scope = 'global'"),
            &[&normalized],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = existing_global {
        let tag = row_to_tag(&row);
        return Ok(Json(CreateTagResponse {
            tag,
            redirected_to_global: true,
            near_matches: vec![],
        }));
    }

    if effective_scope == "private" {
        let existing_private = conn
            .query_opt(
                &format!(
                    "{TAG_SELECT} WHERE scope = 'private' AND owner_user_id = $1 AND normalized_name = $2"
                ),
                &[&user.id(), &normalized],
            )
            .await
            .map_err(db::query_error)?;
        if existing_private.is_some() {
            return Err(conflict("A tag with this name already exists"));
        }
    }

    let near_matches: Vec<NearMatch> = if req.include_near_matches {
        let tags = find_near_global_tags(&conn, &normalized).await?;
        tags.into_iter()
            .map(|t| NearMatch {
                id: t.id,
                name: t.name,
                color: t.color,
                normalized_name: t.normalized_name,
                scope: t.scope,
            })
            .collect()
    } else {
        vec![]
    };

    // insert
    let owner_user_id: Option<i32> = if effective_scope == "private" {
        Some(user.id())
    } else {
        None
    };
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    let row = tx
        .query_one(
            "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES ($1,$2,$3,$4,$5,NOW(),NOW())
             RETURNING id, name, normalized_name, scope, owner_user_id, color, created_at::text, updated_at::text",
            &[&req.name, &normalized, &effective_scope, &owner_user_id, &color_hex],
        )
        .await;
    match row {
        Ok(r) => {
            let tag = row_to_tag(&r);
            tx.commit().await.map_err(db::query_error)?;
            Ok(Json(CreateTagResponse {
                tag,
                redirected_to_global: false,
                near_matches,
            }))
        }
        Err(e) => {
            let _ = tx.rollback().await;
            // unique violation
            if e.code().map(|c| c.code()) == Some("23505") {
                return Err(conflict("A tag with this name already exists"));
            }
            Err(db::query_error(e))
        }
    }
}

/// Rename or recolor a tag.
#[utoipa::path(
    patch,
    path = "/api/v2/tags/{tag_id}",
    tag = "tags",
    operation_id = "update_tag",
    params(("tag_id" = i32, Path, description = "Tag id")),
    request_body = UpdateTagRequest,
    responses(
        (status = 200, description = "The updated tag", body = Tag),
        (status = 400, description = "Rejected value (application/json), or a malformed path id or JSON body (plain text)", content((crate::ErrorBody<'static> = "application/json"), (String = "text/plain"))),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 403, description = "Not allowed to change this tag", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 409, description = "Name or assignment already exists", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "JSON body does not match the request schema (plain text)"),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn update_tag(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(tag_id): Path<i32>,
    Json(req): Json<UpdateTagRequest>,
) -> Result<Json<Tag>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tag = load_tag_conn(&conn, tag_id).await?;
    let mut tag = match tag {
        Some(t) => t,
        None => return Err(not_found(&format!("Tag {tag_id} does not exist"))),
    };
    if tag.scope == "private" && tag.owner_user_id != Some(user.id()) {
        return Err(not_found(&format!("Tag {tag_id} does not exist")));
    }
    let is_admin = is_admin_conn(&conn, user.id()).await?;
    if tag.scope == "global" {
        if !is_admin {
            return Err(forbidden("Only administrators can edit global tags"));
        }
    } else if tag.owner_user_id != Some(user.id()) {
        return Err(forbidden("You can only edit your own private tags"));
    }

    if req.name.is_none() && req.color.is_none() {
        return Ok(Json(tag));
    }

    if let Some(name) = &req.name {
        let normalized = normalize_tag_name(name);
        if normalized.is_empty() {
            return Err(bad_request("Tag name cannot be empty"));
        }
        if normalized != tag.normalized_name {
            // global collision
            let existing = conn
                .query_opt(
                    &format!("{TAG_SELECT} WHERE normalized_name = $1 AND scope = 'global'"),
                    &[&normalized],
                )
                .await
                .map_err(db::query_error)?;
            if existing.is_some() {
                return Err(conflict(&format!(
                    "A global tag named '{name}' already exists"
                )));
            }
            if let ("private", Some(owner_id)) = (tag.scope.as_str(), tag.owner_user_id) {
                let dup = conn
                    .query_opt(
                        &format!(
                            "{TAG_SELECT} WHERE scope = 'private' AND owner_user_id = $1 AND normalized_name = $2"
                        ),
                        &[&owner_id, &normalized],
                    )
                    .await
                    .map_err(db::query_error)?;
                if let Some(d) = dup {
                    let dtag = row_to_tag(&d);
                    if dtag.id != tag.id {
                        return Err(conflict("A tag with this name already exists"));
                    }
                }
            }
        }
        tag.name = name.clone();
        tag.normalized_name = normalized;
    }
    if let Some(color) = &req.color {
        let (_, hex) = validate_color(color)?;
        tag.color = hex;
    }

    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    let row = tx
        .query_one(
            "UPDATE tags SET name=$1, normalized_name=$2, color=$3, updated_at=NOW()
             WHERE id=$4
             RETURNING id, name, normalized_name, scope, owner_user_id, color, created_at::text, updated_at::text",
            &[&tag.name, &tag.normalized_name, &tag.color, &tag.id],
        )
        .await;
    match row {
        Ok(r) => {
            let updated = row_to_tag(&r);
            tx.commit().await.map_err(db::query_error)?;
            Ok(Json(updated))
        }
        Err(e) => {
            let _ = tx.rollback().await;
            if e.code().map(|c| c.code()) == Some("23505") {
                return Err(conflict("A tag with this name already exists"));
            }
            Err(db::query_error(e))
        }
    }
}

/// Delete a tag and its assignments.
#[utoipa::path(
    delete,
    path = "/api/v2/tags/{tag_id}",
    tag = "tags",
    operation_id = "delete_tag",
    params(("tag_id" = i32, Path, description = "Tag id")),
    responses(
        (status = 200, description = "What the delete removed", body = TagDeleteResponse),
        (status = 400, description = "Path id is not an integer (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 403, description = "Not allowed to change this tag", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn delete_tag(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(tag_id): Path<i32>,
) -> Result<Json<TagDeleteResponse>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tag = load_tag_conn(&conn, tag_id).await?;
    let tag = match tag {
        Some(t) => t,
        None => return Err(not_found(&format!("Tag {tag_id} does not exist"))),
    };
    if tag.scope == "private" && tag.owner_user_id != Some(user.id()) {
        return Err(not_found(&format!("Tag {tag_id} does not exist")));
    }
    let is_admin = is_admin_conn(&conn, user.id()).await?;
    if tag.scope == "global" {
        if !is_admin {
            return Err(forbidden("Only administrators can delete global tags"));
        }
    } else if tag.owner_user_id != Some(user.id()) {
        return Err(forbidden("You can only delete your own private tags"));
    }

    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    let del_assign = tx
        .execute("DELETE FROM tag_assignments WHERE tag_id = $1", &[&tag_id])
        .await
        .map_err(db::query_error)?;
    let del_tag = tx
        .execute("DELETE FROM tags WHERE id = $1", &[&tag_id])
        .await
        .map_err(db::query_error)?;
    if del_tag == 0 {
        let _ = tx.rollback().await;
        return Err(not_found(&format!("Tag {tag_id} does not exist")));
    }
    tx.commit().await.map_err(db::query_error)?;
    let refs = BTreeMap::new();
    Ok(Json(TagDeleteResponse {
        tag_id,
        assignments_removed: del_assign as i64,
        references_removed_by_consumers: refs,
    }))
}

/// Count what deleting a tag would remove.
#[utoipa::path(
    get,
    path = "/api/v2/tags/{tag_id}/usage",
    tag = "tags",
    operation_id = "get_tag_usage",
    params(("tag_id" = i32, Path, description = "Tag id")),
    responses(
        (status = 200, description = "Assignment counts", body = TagUsageResponse),
        (status = 400, description = "Path id is not an integer (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_tag_usage(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(tag_id): Path<i32>,
) -> Result<Json<TagUsageResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let tag = load_tag_conn(&conn, tag_id).await?;
    let tag = match tag {
        Some(t) => t,
        None => return Err(not_found(&format!("Tag {tag_id} does not exist"))),
    };
    if tag.scope == "private" && tag.owner_user_id != Some(user.id()) {
        return Err(not_found(&format!("Tag {tag_id} does not exist")));
    }
    let total: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM tag_assignments WHERE tag_id = $1",
            &[&tag_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let rows = conn
        .query(
            "SELECT target_type, COUNT(*)::bigint FROM tag_assignments WHERE tag_id = $1 GROUP BY target_type",
            &[&tag_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut by_type = BTreeMap::new();
    for row in rows {
        let tt: String = row.get(0);
        let c: i64 = row.get(1);
        by_type.insert(tt, c);
    }
    Ok(Json(TagUsageResponse {
        tag_id,
        total_assignments: total,
        assignments_by_target_type: by_type,
        references_removed_by_consumers: BTreeMap::new(),
    }))
}

/// Assign a tag to one target.
#[utoipa::path(
    post,
    path = "/api/v2/tags/{tag_id}/assignments",
    tag = "tags",
    operation_id = "assign_tag",
    params(("tag_id" = i32, Path, description = "Tag id")),
    request_body = AssignTagRequest,
    responses(
        (status = 200, description = "The new assignment", body = TagAssignmentResponse),
        (status = 400, description = "Rejected value (application/json), or a malformed path id or JSON body (plain text)", content((crate::ErrorBody<'static> = "application/json"), (String = "text/plain"))),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 403, description = "Not allowed to change this tag", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 409, description = "Name or assignment already exists", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "JSON body does not match the request schema (plain text)"),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn assign_tag(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(tag_id): Path<i32>,
    Json(req): Json<AssignTagRequest>,
) -> Result<Json<TagAssignmentResponse>, ApiError> {
    let mut conn = db::checkout(&state).await?;
    let tag = load_tag_conn(&conn, tag_id).await?;
    let tag = match tag {
        Some(t) => t,
        None => return Err(not_found(&format!("Tag {tag_id} does not exist"))),
    };
    let is_global = tag.scope == "global";
    if is_global {
        let is_admin = is_admin_conn(&conn, user.id()).await?;
        if !is_admin {
            return Err(forbidden("Only administrators can assign global tags"));
        }
    } else if tag.owner_user_id != Some(user.id()) {
        return Err(forbidden("You can only assign your own private tags"));
    }
    let enforce = !is_global;
    validate_target_conn(&conn, user.id(), &req.target_type, req.target_id, enforce).await?;

    // transaction
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    // insert if not exists
    let existing = tx
        .query_opt(
            "SELECT id, created_at::text FROM tag_assignments WHERE tag_id=$1 AND target_type=$2 AND target_id=$3",
            &[&tag_id, &req.target_type, &req.target_id],
        )
        .await
        .map_err(db::query_error)?;
    let assignment_id: i32;
    let created_at: String;
    if let Some(row) = existing {
        assignment_id = row.get(0);
        created_at = row.get(1);
    } else {
        match tx
            .query_one(
                "INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at) VALUES ($1,$2,$3,NOW()) RETURNING id, created_at::text",
                &[&tag_id, &req.target_type, &req.target_id],
            )
            .await
        {
            Ok(r) => {
                assignment_id = r.get(0);
                created_at = r.get(1);
            }
            Err(e) => {
                let _ = tx.rollback().await;
                if e.code().map(|c| c.code()) == Some("23505") {
                    return Err(conflict("This tag is already assigned to that target"));
                }
                return Err(db::query_error(e));
            }
        }
    }
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(TagAssignmentResponse {
        id: assignment_id,
        tag_id,
        target_type: req.target_type,
        target_id: req.target_id,
        created_at,
    }))
}

/// Remove a tag from one target.
#[utoipa::path(
    delete,
    path = "/api/v2/tags/{tag_id}/assignments/{target_type}/{target_id}",
    tag = "tags",
    operation_id = "unassign_tag",
    params(("tag_id" = i32, Path, description = "Tag id"),
        ("target_type" = TagTargetType, Path, description = "Target kind"),
        ("target_id" = i32, Path, description = "Target id")),
    responses(
        (status = 200, description = "The removed assignment", body = TagAssignmentResponse),
        (status = 400, description = "Unsupported target type (application/json), or a malformed path id (plain text)", content((crate::ErrorBody<'static> = "application/json"), (String = "text/plain"))),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 403, description = "Not allowed to change this tag", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn unassign_tag(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path((tag_id, target_type, target_id)): Path<(i32, String, i32)>,
) -> Result<Json<TagAssignmentResponse>, ApiError> {
    validate_supported_target_type(&target_type)?;
    let req = AssignTagRequest {
        target_type,
        target_id,
    };
    let mut conn = db::checkout(&state).await?;
    let tag = load_tag_conn(&conn, tag_id).await?;
    let tag = match tag {
        Some(t) => t,
        None => return Err(not_found(&format!("Tag {tag_id} does not exist"))),
    };
    if tag.scope == "global" {
        let is_admin = is_admin_conn(&conn, user.id()).await?;
        if !is_admin {
            return Err(forbidden("Only administrators can unassign global tags"));
        }
    } else if tag.owner_user_id != Some(user.id()) {
        return Err(forbidden("You can only unassign your own private tags"));
    }

    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    let row = tx
        .query_opt(
            "SELECT id, created_at::text FROM tag_assignments WHERE tag_id=$1 AND target_type=$2 AND target_id=$3",
            &[&tag_id, &req.target_type, &req.target_id],
        )
        .await
        .map_err(db::query_error)?;
    let (assignment_id, created_at) = match row {
        Some(r) => (r.get::<_, i32>(0), r.get::<_, String>(1)),
        None => {
            let _ = tx.rollback().await;
            return Err(not_found(&format!(
                "Tag {} is not assigned to this {}",
                tag_id, req.target_type
            )));
        }
    };
    tx.execute(
        "DELETE FROM tag_assignments WHERE tag_id=$1 AND target_type=$2 AND target_id=$3",
        &[&tag_id, &req.target_type, &req.target_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(TagAssignmentResponse {
        id: assignment_id,
        tag_id,
        target_type: req.target_type,
        target_id: req.target_id,
        created_at,
    }))
}

/// Assign one tag to many targets; other tags are untouched.
#[utoipa::path(
    post,
    path = "/api/v2/tags/{tag_id}/assignment-batches",
    tag = "tags",
    operation_id = "bulk_assign_tag",
    params(("tag_id" = i32, Path, description = "Tag id")),
    request_body = BulkAssignRequest,
    responses(
        (status = 200, description = "Per-target outcome", body = BulkAssignResponse),
        (status = 400, description = "Rejected value (application/json), or a malformed path id or JSON body (plain text)", content((crate::ErrorBody<'static> = "application/json"), (String = "text/plain"))),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 403, description = "Not allowed to change this tag", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 409, description = "Name or assignment already exists", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "JSON body does not match the request schema (plain text)"),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn bulk_assign_tag(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(tag_id): Path<i32>,
    Json(req): Json<BulkAssignRequest>,
) -> Result<Json<BulkAssignResponse>, ApiError> {
    let requested_ids: Vec<i32> = {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for id in &req.target_ids {
            if seen.insert(*id) {
                out.push(*id);
            }
        }
        out
    };
    if requested_ids.is_empty() {
        return Err(bad_request("At least one target id is required"));
    }
    if !["Issue", "Thread", "ReadingList"].contains(&req.target_type.as_str()) {
        return Err(bad_request("Unsupported target type"));
    }
    let mut conn = db::checkout(&state).await?;
    let tag = load_tag_conn(&conn, tag_id).await?;
    let tag = match tag {
        Some(t) => t,
        None => return Err(not_found(&format!("Tag {tag_id} does not exist"))),
    };
    let is_global = tag.scope == "global";
    if is_global {
        let is_admin = is_admin_conn(&conn, user.id()).await?;
        if !is_admin {
            return Err(forbidden("Only administrators can assign global tags"));
        }
    } else if tag.owner_user_id != Some(user.id()) {
        return Err(forbidden("You can only assign your own private tags"));
    }
    let enforce = !is_global;

    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    // validate all targets first
    for tid in &requested_ids {
        if let Err(e) = validate_target_tx(&tx, user.id(), &req.target_type, *tid, enforce).await {
            let _ = tx.rollback().await;
            return Err(e);
        }
    }
    // insert
    let mut newly: Vec<i32> = Vec::new();
    let mut already: Vec<i32> = Vec::new();
    for tid in &requested_ids {
        let ex = tx
            .query_opt(
                "SELECT id FROM tag_assignments WHERE tag_id=$1 AND target_type=$2 AND target_id=$3",
                &[&tag_id, &req.target_type, tid],
            )
            .await
            .map_err(db::query_error)?;
        if ex.is_some() {
            already.push(*tid);
            continue;
        }
        match tx
            .execute(
                "INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at) VALUES ($1,$2,$3,NOW())",
                &[&tag_id, &req.target_type, tid],
            )
            .await
        {
            Ok(_) => newly.push(*tid),
            Err(e) => {
                let _ = tx.rollback().await;
                if e.code().map(|c| c.code()) == Some("23505") {
                    return Err(conflict("This tag is already assigned to one of those targets"));
                }
                return Err(db::query_error(e));
            }
        }
    }
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(BulkAssignResponse {
        tag_id,
        target_type: req.target_type,
        requested_ids,
        affected_ids: newly,
        already_ids: already,
        still_inherited_ids: vec![],
    }))
}

/// Remove one tag from many targets; other tags are untouched.
#[utoipa::path(
    post,
    path = "/api/v2/tags/{tag_id}/unassignment-batches",
    tag = "tags",
    operation_id = "bulk_unassign_tag",
    params(("tag_id" = i32, Path, description = "Tag id")),
    request_body = BulkAssignRequest,
    responses(
        (status = 200, description = "Per-target outcome", body = BulkAssignResponse),
        (status = 400, description = "Rejected value (application/json), or a malformed path id or JSON body (plain text)", content((crate::ErrorBody<'static> = "application/json"), (String = "text/plain"))),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 403, description = "Not allowed to change this tag", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 422, description = "JSON body does not match the request schema (plain text)"),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn bulk_unassign_tag(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(tag_id): Path<i32>,
    Json(req): Json<BulkAssignRequest>,
) -> Result<Json<BulkAssignResponse>, ApiError> {
    let requested_ids: Vec<i32> = {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for id in &req.target_ids {
            if seen.insert(*id) {
                out.push(*id);
            }
        }
        out
    };
    if requested_ids.is_empty() {
        return Err(bad_request("At least one target id is required"));
    }
    if !["Issue", "Thread", "ReadingList"].contains(&req.target_type.as_str()) {
        return Err(bad_request("Unsupported target type"));
    }
    let mut conn = db::checkout(&state).await?;
    let tag = load_tag_conn(&conn, tag_id).await?;
    let tag = match tag {
        Some(t) => t,
        None => return Err(not_found(&format!("Tag {tag_id} does not exist"))),
    };
    if tag.scope == "global" {
        let is_admin = is_admin_conn(&conn, user.id()).await?;
        if !is_admin {
            return Err(forbidden("Only administrators can unassign global tags"));
        }
    } else if tag.owner_user_id != Some(user.id()) {
        return Err(forbidden("You can only unassign your own private tags"));
    }

    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    let mut removed: Vec<i32> = Vec::new();
    let mut already: Vec<i32> = Vec::new();
    for tid in &requested_ids {
        let ex = tx
            .query_opt(
                "SELECT id FROM tag_assignments WHERE tag_id=$1 AND target_type=$2 AND target_id=$3",
                &[&tag_id, &req.target_type, tid],
            )
            .await
            .map_err(db::query_error)?;
        if ex.is_some() {
            tx.execute(
                "DELETE FROM tag_assignments WHERE tag_id=$1 AND target_type=$2 AND target_id=$3",
                &[&tag_id, &req.target_type, tid],
            )
            .await
            .map_err(db::query_error)?;
            removed.push(*tid);
        } else {
            already.push(*tid);
        }
    }
    tx.commit().await.map_err(db::query_error)?;

    let mut still_inherited: Vec<i32> = Vec::new();
    if req.target_type == "Issue" {
        still_inherited =
            issues_still_inheriting_tag(&conn, user.id(), tag_id, &requested_ids).await?;
    }

    Ok(Json(BulkAssignResponse {
        tag_id,
        target_type: req.target_type,
        requested_ids,
        affected_ids: removed,
        already_ids: already,
        still_inherited_ids: still_inherited,
    }))
}

async fn issues_still_inheriting_tag(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    tag_id: i32,
    issue_ids: &[i32],
) -> Result<Vec<i32>, ApiError> {
    let unique: Vec<i32> = {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for id in issue_ids {
            if seen.insert(*id) {
                out.push(*id);
            }
        }
        out
    };
    if unique.is_empty() {
        return Ok(vec![]);
    }
    // thread_by_issue
    let mut thread_by_issue: BTreeMap<i32, i32> = BTreeMap::new();
    // build IN list
    let placeholders: Vec<String> = (1..=unique.len()).map(|i| format!("${i}")).collect();
    let sql = format!(
        "SELECT i.id, i.thread_id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE i.id IN ({}) AND t.user_id = ${}",
        placeholders.join(","),
        unique.len() + 1
    );
    let mut params: Vec<Box<dyn tokio_postgres::types::ToSql + Send + Sync>> = Vec::new();
    for id in &unique {
        params.push(Box::new(*id));
    }
    params.push(Box::new(user_id));
    let param_refs: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = params
        .iter()
        .map(|p| p.as_ref() as &(dyn tokio_postgres::types::ToSql + Sync))
        .collect();
    let rows = conn
        .query(&sql, &param_refs)
        .await
        .map_err(db::query_error)?;
    for row in rows {
        let iid: i32 = row.get(0);
        let tid: i32 = row.get(1);
        thread_by_issue.insert(iid, tid);
    }

    // lists_by_issue
    let mut lists_by_issue: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    for id in &unique {
        lists_by_issue.insert(*id, vec![]);
    }
    let placeholders2: Vec<String> = (1..=unique.len()).map(|i| format!("${i}")).collect();
    let sql2 = list_membership_select(&placeholders2.join(","), unique.len() + 1);
    let mut params2: Vec<Box<dyn tokio_postgres::types::ToSql + Send + Sync>> = Vec::new();
    for id in &unique {
        params2.push(Box::new(*id));
    }
    params2.push(Box::new(user_id));
    let param_refs2: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = params2
        .iter()
        .map(|p| p.as_ref() as &(dyn tokio_postgres::types::ToSql + Sync))
        .collect();
    let rows2 = conn
        .query(&sql2, &param_refs2)
        .await
        .map_err(db::query_error)?;
    for row in rows2 {
        let iid: i32 = row.get(0);
        let pid: i32 = row.get(1);
        lists_by_issue.entry(iid).or_default().push(pid);
    }

    // targets
    let mut target_set: BTreeSet<(String, i32)> = BTreeSet::new();
    for tid in thread_by_issue.values() {
        target_set.insert(("Thread".to_string(), *tid));
    }
    let mut list_ids: BTreeSet<i32> = BTreeSet::new();
    for lists in lists_by_issue.values() {
        for lid in lists {
            list_ids.insert(*lid);
        }
    }
    for lid in &list_ids {
        target_set.insert(("ReadingList".to_string(), *lid));
    }
    let targets: Vec<(String, i32)> = target_set.into_iter().collect();

    // holder threads/lists with tag
    let mut holder_threads: BTreeSet<i32> = BTreeSet::new();
    let mut holder_lists: BTreeSet<i32> = BTreeSet::new();
    if !targets.is_empty() {
        // query assignments for these targets with tag_id
        // build condition
        let mut cond_strs: Vec<String> = Vec::new();
        let mut params3: Vec<Box<dyn tokio_postgres::types::ToSql + Send + Sync>> = Vec::new();
        let mut idx = 1;
        for (tt, tid) in &targets {
            cond_strs.push(format!(
                "(target_type = ${} AND target_id = ${})",
                idx,
                idx + 1
            ));
            params3.push(Box::new(tt.clone()));
            params3.push(Box::new(*tid));
            idx += 2;
        }
        let tag_param = idx;
        params3.push(Box::new(tag_id));
        let sql3 = format!(
            "SELECT target_type, target_id FROM tag_assignments WHERE tag_id = ${} AND ({})",
            tag_param,
            cond_strs.join(" OR ")
        );
        let param_refs3: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = params3
            .iter()
            .map(|p| p.as_ref() as &(dyn tokio_postgres::types::ToSql + Sync))
            .collect();
        let rows3 = conn
            .query(&sql3, &param_refs3)
            .await
            .map_err(db::query_error)?;
        for row in rows3 {
            let tt: String = row.get(0);
            let tid: i32 = row.get(1);
            if tt == "Thread" {
                holder_threads.insert(tid);
            } else if tt == "ReadingList" {
                holder_lists.insert(tid);
            }
        }
    }

    let mut still = Vec::new();
    for issue_id in &unique {
        let mut inherited = false;
        if let Some(tid) = thread_by_issue.get(issue_id) {
            if holder_threads.contains(tid) {
                inherited = true;
            }
        }
        if !inherited {
            if let Some(lists) = lists_by_issue.get(issue_id) {
                for lid in lists {
                    if holder_lists.contains(lid) {
                        inherited = true;
                        break;
                    }
                }
            }
        }
        if inherited {
            still.push(*issue_id);
        }
    }
    Ok(still)
}

// ---------------------------------------------------------------------------
// Effective tags handlers
// ---------------------------------------------------------------------------

/// Read an issue's direct and inherited tags.
#[utoipa::path(
    get,
    path = "/api/v2/tags/effective/issues/{issue_id}",
    tag = "tags",
    operation_id = "effective_tags_for_issue",
    params(("issue_id" = i32, Path, description = "Issue id")),
    responses(
        (status = 200, description = "Direct and effective tags", body = EffectiveTagsResponse),
        (status = 400, description = "Path id is not an integer (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn effective_for_issue(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(issue_id): Path<i32>,
) -> Result<Json<EffectiveTagsResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let user_id = user.id();
    // issue owned
    let row = conn
        .query_opt(
            "SELECT i.issue_number, i.thread_id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE i.id=$1 AND t.user_id=$2",
            &[&issue_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let (issue_number, thread_id): (String, i32) = match row {
        Some(r) => (r.get(0), r.get(1)),
        None => return Err(not_found(&format!("Issue {issue_id} does not exist"))),
    };
    // thread owned (already by join)
    let thread_row = conn
        .query_opt(
            "SELECT title FROM threads WHERE id=$1 AND user_id=$2",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let thread_title: String = match thread_row {
        Some(r) => r.get(0),
        None => return Err(not_found(&format!("Issue {issue_id} does not exist"))),
    };

    // Reading Lists containing the issue for this reader (canonical
    // entries only, see list_membership_select)
    let list_rows = conn
        .query(list_membership_select_one(), &[&issue_id, &user_id])
        .await
        .map_err(db::query_error)?;
    let mut list_names: BTreeMap<i32, String> = BTreeMap::new();
    for r in &list_rows {
        list_names.insert(r.get(0), r.get(1));
    }

    let mut targets: Vec<(String, i32)> = vec![
        ("Issue".to_string(), issue_id),
        ("Thread".to_string(), thread_id),
    ];
    for lid in list_names.keys() {
        targets.push(("ReadingList".to_string(), *lid));
    }

    let assignments = visible_assignments_conn(&conn, user_id, &targets).await?;

    let mut display_names: BTreeMap<(String, i32), String> = BTreeMap::new();
    display_names.insert(("Issue".to_string(), issue_id), format!("#{issue_number}"));
    display_names.insert(("Thread".to_string(), thread_id), thread_title.clone());
    for (lid, lname) in &list_names {
        display_names.insert(("ReadingList".to_string(), *lid), lname.clone());
    }

    let mut rows: Vec<(Tag, String, i32, String)> = Vec::new();
    for (tag, tt, tid) in assignments {
        let dn = display_names
            .get(&(tt.clone(), tid))
            .cloned()
            .unwrap_or_default();
        rows.push((tag, tt, tid, dn));
    }

    let resp = combine_assignments("Issue", issue_id, rows);
    Ok(Json(resp))
}

/// Read a thread's direct and inherited tags.
#[utoipa::path(
    get,
    path = "/api/v2/tags/effective/threads/{thread_id}",
    tag = "tags",
    operation_id = "effective_tags_for_thread",
    params(("thread_id" = i32, Path, description = "Thread id")),
    responses(
        (status = 200, description = "Direct and effective tags", body = EffectiveTagsResponse),
        (status = 400, description = "Path id is not an integer (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn effective_for_thread(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(thread_id): Path<i32>,
) -> Result<Json<EffectiveTagsResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let user_id = user.id();
    let thread_row = conn
        .query_opt(
            "SELECT title FROM threads WHERE id=$1 AND user_id=$2",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let thread_title: String = match thread_row {
        Some(r) => r.get(0),
        None => return Err(not_found(&format!("Thread {thread_id} does not exist"))),
    };

    let targets = vec![("Thread".to_string(), thread_id)];
    let assignments = visible_assignments_conn(&conn, user_id, &targets).await?;

    let mut rows: Vec<(Tag, String, i32, String)> = Vec::new();
    for (tag, tt, tid) in assignments {
        rows.push((tag, tt, tid, thread_title.clone()));
    }
    let resp = combine_assignments("Thread", thread_id, rows);
    Ok(Json(resp))
}

/// Read effective tags for every issue in one thread.
#[utoipa::path(
    get,
    path = "/api/v2/tags/effective/threads/{thread_id}/issues",
    tag = "tags",
    operation_id = "effective_tags_for_thread_issues",
    params(("thread_id" = i32, Path, description = "Thread id")),
    responses(
        (status = 200, description = "Effective tags per issue", body = ThreadIssuesEffectiveTagsResponse),
        (status = 400, description = "Path id is not an integer (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag or target not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn thread_issues_effective(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(thread_id): Path<i32>,
) -> Result<Json<ThreadIssuesEffectiveTagsResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let user_id = user.id();
    let thread_row = conn
        .query_opt(
            "SELECT title FROM threads WHERE id=$1 AND user_id=$2",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let thread_title: String = match thread_row {
        Some(r) => r.get(0),
        None => return Err(not_found(&format!("Thread {thread_id} does not exist"))),
    };

    // issues in thread
    let issue_rows = conn
        .query(
            "SELECT id, issue_number FROM issues WHERE thread_id=$1 ORDER BY position, id",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut issue_ids: Vec<i32> = Vec::new();
    let mut issue_numbers: BTreeMap<i32, String> = BTreeMap::new();
    for r in &issue_rows {
        let iid: i32 = r.get(0);
        let num: String = r.get(1);
        issue_ids.push(iid);
        issue_numbers.insert(iid, num);
    }
    if issue_ids.is_empty() {
        return Ok(Json(ThreadIssuesEffectiveTagsResponse {
            thread_id,
            issues: vec![],
        }));
    }

    // Reading Lists containing the issues for this reader (canonical
    // entries only, see list_membership_select)
    let placeholders: Vec<String> = (1..=issue_ids.len()).map(|i| format!("${i}")).collect();
    let list_sql = list_membership_select(&placeholders.join(","), issue_ids.len() + 1);
    let mut params: Vec<Box<dyn tokio_postgres::types::ToSql + Send + Sync>> = Vec::new();
    for id in &issue_ids {
        params.push(Box::new(*id));
    }
    params.push(Box::new(user_id));
    let param_refs: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = params
        .iter()
        .map(|p| p.as_ref() as &(dyn tokio_postgres::types::ToSql + Sync))
        .collect();
    let list_rows = conn
        .query(&list_sql, &param_refs)
        .await
        .map_err(db::query_error)?;

    let mut lists_by_issue: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    let mut list_names: BTreeMap<i32, String> = BTreeMap::new();
    for iid in &issue_ids {
        lists_by_issue.insert(*iid, vec![]);
    }
    for r in &list_rows {
        let iid: i32 = r.get(0);
        let lid: i32 = r.get(1);
        let lname: String = r.get(2);
        list_names.insert(lid, lname);
        lists_by_issue.entry(iid).or_default().push(lid);
    }

    // targets
    let mut targets: Vec<(String, i32)> = vec![("Thread".to_string(), thread_id)];
    for iid in &issue_ids {
        targets.push(("Issue".to_string(), *iid));
    }
    for lid in list_names.keys() {
        targets.push(("ReadingList".to_string(), *lid));
    }
    let assignments = visible_assignments_conn(&conn, user_id, &targets).await?;

    let mut display_names: BTreeMap<(String, i32), String> = BTreeMap::new();
    display_names.insert(("Thread".to_string(), thread_id), thread_title.clone());
    for (iid, num) in &issue_numbers {
        display_names.insert(("Issue".to_string(), *iid), format!("#{num}"));
    }
    for (lid, lname) in &list_names {
        display_names.insert(("ReadingList".to_string(), *lid), lname.clone());
    }

    let mut all_rows: Vec<(Tag, String, i32, String)> = Vec::new();
    for (tag, tt, tid) in assignments {
        let dn = display_names
            .get(&(tt.clone(), tid))
            .cloned()
            .unwrap_or_default();
        all_rows.push((tag, tt, tid, dn));
    }

    let mut results: Vec<EffectiveTagsResponse> = Vec::new();
    for iid in &issue_ids {
        let list_ids_for_issue: BTreeSet<i32> = lists_by_issue
            .get(iid)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect();
        let contributing: Vec<(Tag, String, i32, String)> = all_rows
            .iter()
            .filter(|(_, tt, tid, _)| {
                (*tt == "Issue" && *tid == *iid)
                    || (*tt == "Thread" && *tid == thread_id)
                    || (*tt == "ReadingList" && list_ids_for_issue.contains(tid))
            })
            .cloned()
            .collect();
        results.push(combine_assignments("Issue", *iid, contributing));
    }

    Ok(Json(ThreadIssuesEffectiveTagsResponse {
        thread_id,
        issues: results,
    }))
}

/// The runtime mount and canonical contract share one registration (#6764).
pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    // utoipa-axum registers one path per `routes!` call.
    OpenApiRouter::new()
        .routes(utoipa_axum::routes!(list_tags, create_tag))
        .routes(utoipa_axum::routes!(effective_for_issue))
        .routes(utoipa_axum::routes!(effective_for_thread))
        .routes(utoipa_axum::routes!(thread_issues_effective))
        .routes(utoipa_axum::routes!(get_tag, update_tag, delete_tag))
        .routes(utoipa_axum::routes!(get_tag_usage))
        .routes(utoipa_axum::routes!(assign_tag))
        .routes(utoipa_axum::routes!(unassign_tag))
        .routes(utoipa_axum::routes!(bulk_assign_tag))
        .routes(utoipa_axum::routes!(bulk_unassign_tag))
}

#[cfg(test)]
mod contract_tests;

#[cfg(test)]
mod db_tests {
    use super::*;
    use crate::auth::AuthenticatedUser;
    use axum::extract::{Path, State};

    async fn fixture() -> (
        Arc<AppState>,
        tokio_postgres::Client,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let guard = crate::test_support::reset_for_test(&state).await;
        let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (1, 'reader-1'); \
                 INSERT INTO threads (id, user_id, title, issues_remaining, \
                     status, queue_position) \
                 VALUES (10, 1, 'Cable', 1, 'active', 1);",
            )
            .await
            .expect("seed canonical schema");
        (state, client, guard)
    }

    #[tokio::test]
    async fn tag_mutations_persist_through_the_handlers() {
        let (state, client, _db) = fixture().await;
        let Json(created) = create_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Json(CreateTagRequest {
                name: "Reading".into(),
                color: "red".into(),
                scope: "private".into(),
                include_near_matches: true,
            }),
        )
        .await
        .expect("create tag");
        let tag_id = created.tag.id;

        let Json(updated) = update_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(tag_id),
            Json(UpdateTagRequest {
                name: Some("Reading list".into()),
                color: Some("blue".into()),
            }),
        )
        .await
        .expect("update tag");
        assert_eq!(updated.name, "Reading list");
        assert_eq!(updated.color, "#3B82F6");

        let Json(assigned) = assign_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(tag_id),
            Json(AssignTagRequest {
                target_type: "Thread".into(),
                target_id: 10,
            }),
        )
        .await
        .expect("assign tag");
        assert_eq!(assigned.target_id, 10);

        let Json(bulk) = bulk_assign_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(tag_id),
            Json(BulkAssignRequest {
                target_type: "Thread".into(),
                target_ids: vec![10],
            }),
        )
        .await
        .expect("bulk assign");
        assert_eq!(bulk.tag_id, tag_id);

        let Json(bulk_removed) = bulk_unassign_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(tag_id),
            Json(BulkAssignRequest {
                target_type: "Thread".into(),
                target_ids: vec![10],
            }),
        )
        .await
        .expect("bulk unassign");
        assert_eq!(bulk_removed.tag_id, tag_id);

        let _reassigned = assign_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(tag_id),
            Json(AssignTagRequest {
                target_type: "Thread".into(),
                target_id: 10,
            }),
        )
        .await
        .expect("re-assign tag");
        let Json(unassigned) = unassign_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path((tag_id, "Thread".to_string(), 10)),
        )
        .await
        .expect("unassign tag");
        assert_eq!(unassigned.tag_id, tag_id);

        let Json(deleted) = delete_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(tag_id),
        )
        .await
        .expect("delete tag");
        assert_eq!(deleted.tag_id, tag_id);
        let row = client
            .query_one("SELECT count(*) FROM tags WHERE id=$1", &[&tag_id])
            .await
            .expect("tag row");
        assert_eq!(row.get::<_, i64>(0), 0);
    }

    /// #6509: a tag on a canonical Reading List is inherited by its issues;
    /// a foreign list is invisible (404) and legacy Plan rows never inherit.
    #[tokio::test]
    async fn reading_list_tag_inherits_to_member_issues_6509() {
        let (state, client, _db) = fixture().await;
        client
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (2, 'reader-2'); \
                 INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) \
                 VALUES (100, 10, '1', 'unread', 1, NOW()), (101, 10, '2', 'unread', 2, NOW()); \
                 INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at) \
                 VALUES (50, 1, 'Ultimate reading order', 'loose', NOW(), NOW()), \
                        (51, 2, 'Foreign list', 'loose', NOW(), NOW()); \
                 INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at) \
                 VALUES (50, 100, 1, NOW()), (50, 101, 2, NOW()), (51, 100, 1, NOW()); \
                 INSERT INTO continuity_plans \
                   (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at) \
                 VALUES (60, 1, 'Legacy plan', 'informational', \
                         '[{\"id\":\"n1\",\"node_type\":\"issue\",\"ref_id\":100}]'::json, \
                         '[]'::json, NOW(), NOW()); \
                 INSERT INTO reading_plan_issues \
                   (plan_id, occurrence_id, issue_id, lane_id, display_position) \
                 VALUES (60, 'occ-6509', 100, 'main', 0);",
            )
            .await
            .expect("seed lists and legacy plan");

        let Json(created) = create_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Json(CreateTagRequest {
                name: "Ultimate".into(),
                color: "red".into(),
                scope: "private".into(),
                include_near_matches: true,
            }),
        )
        .await
        .expect("create tag");
        let tag_id = created.tag.id;

        let Json(assigned) = assign_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(tag_id),
            Json(AssignTagRequest {
                target_type: "ReadingList".into(),
                target_id: 50,
            }),
        )
        .await
        .expect("assign to canonical list");
        assert_eq!(assigned.target_type, "ReadingList");

        let foreign = assign_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(tag_id),
            Json(AssignTagRequest {
                target_type: "ReadingList".into(),
                target_id: 51,
            }),
        )
        .await;
        assert_eq!(
            ApiError::status(&foreign.expect_err("foreign list must be hidden")),
            axum::http::StatusCode::NOT_FOUND
        );

        let Json(effective) = effective_for_issue(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(100),
        )
        .await
        .expect("effective tags");
        assert!(
            effective.effective_tags.iter().any(|entry| {
                entry.tag.id == tag_id
                    && entry.sources.iter().any(|source| {
                        source.target_type == "ReadingList"
                            && source.target_id == 50
                            && source.display_name == "Ultimate reading order"
                    })
            }),
            "list tag must inherit to member issue: {effective:?}"
        );

        // Bulk unassign reports the issue as still inherited through the list.
        let Json(removed) = bulk_unassign_tag(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(tag_id),
            Json(BulkAssignRequest {
                target_type: "Issue".into(),
                target_ids: vec![100],
            }),
        )
        .await
        .expect("bulk unassign issue");
        assert_eq!(removed.still_inherited_ids, vec![100]);

        // Legacy Plan membership alone never inherits the list's tag.
        client
            .execute(
                "INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at) \
                 VALUES ($1, 'ContinuityPlan', 60, NOW()) \
                 ON CONFLICT (tag_id, target_type, target_id) DO NOTHING",
                &[&tag_id],
            )
            .await
            .expect("seed legacy assignment");
        let Json(thread_issues) = thread_issues_effective(
            State(state.clone()),
            AuthenticatedUser::for_test(1),
            Path(10),
        )
        .await
        .expect("thread issue tags");
        let second = thread_issues
            .issues
            .iter()
            .find(|entry| entry.target_id == 101)
            .expect("second issue entry");
        assert!(
            second.effective_tags.iter().any(|entry| {
                entry.tag.id == tag_id
                    && entry
                        .sources
                        .iter()
                        .all(|source| source.target_type != "ContinuityPlan")
            }),
            "legacy plan source must not appear: {second:?}"
        );
    }
}
