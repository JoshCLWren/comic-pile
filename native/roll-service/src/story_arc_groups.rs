//! Owner-scoped story-arc grouping and reviewed Reading List creation (#5960).
//!
//! Arc identity is the numeric ComicVine id inside already-confirmed issue
//! metadata. One bounded, set-based statement groups every owned issue by that
//! stable identity and projects the provider references that are not owned by
//! the reader. No provider I/O, per-row hydration or automatic reading order is
//! performed: a Reading List is only created after the reader reviews the
//! preview and echoes its revision with an explicit confirmation.

use crate::{
    auth::AuthenticatedUser,
    db,
    reading_list::{
        graph_preflight, list_from_row, load_entries, validate_mode, validate_name, ReadingList,
        QUEUE_LOCK_NAMESPACE,
    },
    ApiError, AppState,
};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    Json,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio_postgres::Transaction;

/// Maximum groups returned by one page.
const MAX_PAGE_SIZE: i32 = 50;
/// Default groups per page.
const DEFAULT_PAGE_SIZE: i32 = 20;
/// Maximum owned/provider members projected per arc.
const MAX_MEMBERS_PER_ARC: i32 = 60;

const GROUPS_SQL: &str = r#"
WITH owned_mappings AS MATERIALIZED (
  SELECT ei.id AS identity_id, ei.external_id, ei.external_url,
         ei.metadata_json::jsonb AS metadata
  FROM issue_external_identity_mappings iem
  JOIN external_identities ei ON ei.id=iem.external_identity_id
  JOIN issues i ON i.id=iem.issue_id
  JOIN threads t ON t.id=i.thread_id AND t.user_id=$1
  WHERE iem.status='confirmed' AND ei.provider='comicvine' AND ei.entity_type='issue'
), arc_refs AS (
  SELECT DISTINCT ON (arc_id) arc_id, reference FROM (
    SELECT (arc.value->>'id')::int AS arc_id, arc.value AS reference, arc.ordinality
    FROM owned_mappings m
    CROSS JOIN LATERAL jsonb_array_elements(
      CASE WHEN jsonb_typeof(COALESCE(m.metadata->'story_arc_credits', m.metadata->'story_arcs'))='array'
      THEN COALESCE(m.metadata->'story_arc_credits', m.metadata->'story_arcs')
      ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS arc(value, ordinality)
    WHERE (arc.value->>'id') ~ '^[0-9]{1,9}$'
      AND ($2::int IS NULL OR (arc.value->>'id')::int = $2)
    ORDER BY (arc.value->>'id')::int, arc.ordinality
  ) expanded
), page_arcs AS (
  SELECT arc_id, reference FROM arc_refs ORDER BY arc_id OFFSET $3 LIMIT $4::int
), provider_members AS MATERIALIZED (
  SELECT p.arc_id, ei.id AS identity_id, ei.external_id, ei.external_url,
         ei.metadata_json::jsonb AS metadata
  FROM page_arcs p
  CROSS JOIN LATERAL (
    SELECT ei.id, ei.external_id, ei.external_url, ei.metadata_json
    FROM external_identities ei
    WHERE ei.provider='comicvine' AND ei.entity_type='issue'
      AND (ei.metadata_json::jsonb @> jsonb_build_object('story_arc_credits',
             jsonb_build_array(jsonb_build_object('id', p.arc_id)))
        OR ei.metadata_json::jsonb @> jsonb_build_object('story_arcs',
             jsonb_build_array(jsonb_build_object('id', p.arc_id))))
    ORDER BY ei.external_id, ei.id LIMIT $5::int
  ) ei
), member_candidates AS (
  SELECT pm.arc_id, pm.identity_id, pm.external_id, pm.external_url, pm.metadata,
         i.id AS issue_id, i.issue_number, i.status,
         t.id AS thread_id, t.title AS thread_title
  FROM provider_members pm
  LEFT JOIN issue_external_identity_mappings iem
    ON iem.external_identity_id=pm.identity_id AND iem.status='confirmed'
  -- A provider identity may be confirmed on another reader's issue. Only an
  -- issue in the current reader's own thread is an owned member; otherwise the
  -- join yields NULL so the reference stays unowned (no cross-reader leak).
  LEFT JOIN issues i ON i.id=iem.issue_id
    AND EXISTS (SELECT 1 FROM threads owned WHERE owned.id=i.thread_id AND owned.user_id=$1)
  LEFT JOIN threads t ON t.id=i.thread_id AND t.user_id=$1
), members AS (
  SELECT DISTINCT ON (arc_id, identity_id) * FROM member_candidates
  ORDER BY arc_id, identity_id, issue_id
), arc_totals AS (
  SELECT p.arc_id,
    (SELECT count(DISTINCT ei.external_id)::int
     FROM external_identities ei
     WHERE ei.provider='comicvine' AND ei.entity_type='issue'
       AND (ei.metadata_json::jsonb @> jsonb_build_object('story_arc_credits',
              jsonb_build_array(jsonb_build_object('id', p.arc_id)))
         OR ei.metadata_json::jsonb @> jsonb_build_object('story_arcs',
              jsonb_build_array(jsonb_build_object('id', p.arc_id))))) AS total
  FROM page_arcs p
), grouped AS (
  SELECT p.arc_id, p.reference, at.total,
    COALESCE((
      SELECT jsonb_agg(jsonb_build_object(
        'comicvine_issue_id', m.external_id,
        'comicvine_url', COALESCE(m.external_url, m.metadata->>'site_detail_url'),
        'issue_id', m.issue_id,
        'thread_id', m.thread_id,
        'thread_title', m.thread_title,
        'series_name', COALESCE(m.metadata->'volume'->>'name', m.thread_title),
        'issue_number', COALESCE(m.metadata->>'issue_number', m.issue_number),
        'story_arc_number', m.metadata->>'story_arc_number',
        'name', m.metadata->>'name',
        'cover_date', m.metadata->>'cover_date',
        'status', m.status
      ) ORDER BY COALESCE(m.metadata->>'story_arc_number', '999999999'),
               COALESCE(m.metadata->>'cover_date', '9999-99-99'),
               COALESCE(m.metadata->>'issue_number', '999999999'),
               m.external_id)
      FROM members m WHERE m.arc_id=p.arc_id
    ), '[]'::jsonb) AS members
  FROM page_arcs p JOIN arc_totals at ON at.arc_id=p.arc_id
)
SELECT COALESCE(jsonb_agg(jsonb_build_object(
  'comicvine_arc_id', g.arc_id,
  'name', g.reference->>'name',
  'comicvine_url', g.reference->>'site_detail_url',
  'total_reference_count', g.total,
  'members', g.members
) ORDER BY g.arc_id), '[]'::jsonb)::text FROM grouped g
"#;

#[derive(Debug, Deserialize, utoipa::IntoParams, utoipa::ToSchema)]
#[into_params(parameter_in = Query)]
pub struct StoryArcGroupListQuery {
    /// Groups per page, 1..=50. Defaults to 20.
    #[serde(default)]
    pub page_size: Option<i32>,
    /// Opaque offset token returned as `next_page_token`.
    #[serde(default)]
    pub page_token: Option<String>,
}

/// One provider issue reference inside a story arc.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct StoryArcGroupMember {
    pub comicvine_issue_id: String,
    pub comicvine_url: Option<String>,
    pub issue_id: Option<i32>,
    pub thread_id: Option<i32>,
    pub thread_title: Option<String>,
    pub series_name: Option<String>,
    pub issue_number: Option<String>,
    pub story_arc_number: Option<String>,
    pub name: Option<String>,
    pub cover_date: Option<String>,
    pub status: Option<String>,
    /// Deterministic order evidence derived from confirmed metadata, or null
    /// when the provider supplies no trustworthy arc position.
    pub order_key: Option<String>,
}

/// A stable ComicVine arc identity with owned and unowned references.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StoryArcGroup {
    pub comicvine_arc_id: i32,
    pub name: String,
    pub comicvine_url: Option<String>,
    pub members: Vec<StoryArcGroupMember>,
    pub total_reference_count: i32,
    pub owned_reference_count: i32,
    pub unowned_reference_count: i32,
    pub reference_limit_reached: bool,
    /// True only when every owned member has deterministic order evidence.
    pub order_known: bool,
    /// Revision the reader must echo when confirming reviewed creation.
    pub revision: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct StoryArcGroupList {
    pub groups: Vec<StoryArcGroup>,
    pub next_page_token: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryArcReadingListCreate {
    /// Stable ComicVine arc id the reader reviewed.
    pub comicvine_arc_id: i32,
    /// Explicit reviewed-creation signal. No list is written unless true.
    #[serde(default)]
    pub confirm: bool,
    /// Revision from the preview the reader reviewed.
    pub expected_revision: String,
    /// Reader-reviewed order. Required when provider order is unknown.
    #[serde(default)]
    pub issue_ids: Option<Vec<i32>>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireGroup {
    comicvine_arc_id: i32,
    name: Option<String>,
    comicvine_url: Option<String>,
    total_reference_count: i32,
    members: Vec<WireMember>,
}

#[derive(Debug, Deserialize)]
struct WireMember {
    comicvine_issue_id: String,
    comicvine_url: Option<String>,
    issue_id: Option<i32>,
    thread_id: Option<i32>,
    thread_title: Option<String>,
    series_name: Option<String>,
    issue_number: Option<String>,
    story_arc_number: Option<String>,
    name: Option<String>,
    cover_date: Option<String>,
    status: Option<String>,
}

fn trimmed(value: Option<String>) -> Option<String> {
    value.and_then(|text| {
        let text = text.trim();
        if text.is_empty() {
            None
        } else {
            Some(text.to_owned())
        }
    })
}

/// Only an explicit numeric arc position is accepted as order evidence.
///
/// Cover dates and series issue numbers describe publication, not arc order;
/// treating them as a position would be automatic ordering from ambiguous
/// metadata, which this resource explicitly refuses.
fn order_key(member: &WireMember) -> Option<String> {
    let number = trimmed(member.story_arc_number.clone())?;
    if !number.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let numeric = number.parse::<i64>().unwrap_or(i64::MAX);
    Some(format!("a{numeric:020}"))
}

fn revision(arc_id: i32, members: &[(i32, Option<String>)]) -> String {
    let mut digest = Sha256::new();
    digest.update(format!("arc:{arc_id}"));
    for (issue_id, key) in members {
        digest.update(format!(
            "|{issue_id}:{}",
            key.as_deref().unwrap_or("unknown")
        ));
    }
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn project_group(wire: WireGroup) -> StoryArcGroup {
    let mut members: Vec<StoryArcGroupMember> = wire
        .members
        .into_iter()
        .map(|member| {
            let key = order_key(&member);
            StoryArcGroupMember {
                comicvine_issue_id: member.comicvine_issue_id,
                comicvine_url: crate::issue_cover::safe_external_link(member.comicvine_url),
                issue_id: member.issue_id,
                thread_id: member.thread_id,
                thread_title: member.thread_title,
                series_name: member.series_name,
                issue_number: member.issue_number,
                story_arc_number: member.story_arc_number,
                name: member.name,
                cover_date: member.cover_date,
                status: member.status,
                order_key: key,
            }
        })
        .collect();
    members.sort_by(|left, right| {
        (
            left.order_key.as_deref().unwrap_or(""),
            left.issue_id.unwrap_or(i32::MAX),
            left.comicvine_issue_id.as_str(),
        )
            .cmp(&(
                right.order_key.as_deref().unwrap_or(""),
                right.issue_id.unwrap_or(i32::MAX),
                right.comicvine_issue_id.as_str(),
            ))
    });
    let owned: Vec<(i32, Option<String>)> = members
        .iter()
        .filter_map(|member| {
            member
                .issue_id
                .map(|issue_id| (issue_id, member.order_key.clone()))
        })
        .collect();
    let owned_reference_count = owned.len() as i32;
    let unowned_reference_count = (members.len() as i32) - owned_reference_count;
    let reference_limit_reached = wire.total_reference_count > members.len() as i32;
    let order_known = !owned.is_empty() && owned.iter().all(|(_, key)| key.is_some());
    let revision = revision(wire.comicvine_arc_id, &owned);
    StoryArcGroup {
        comicvine_arc_id: wire.comicvine_arc_id,
        name: trimmed(wire.name)
            .unwrap_or_else(|| format!("ComicVine arc {}", wire.comicvine_arc_id)),
        comicvine_url: crate::issue_cover::safe_external_link(wire.comicvine_url),
        members,
        total_reference_count: wire.total_reference_count,
        owned_reference_count,
        unowned_reference_count,
        reference_limit_reached,
        order_known,
        revision,
    }
}

fn decode_token(token: Option<&str>) -> Result<i64, ApiError> {
    let Some(token) = token else {
        return Ok(0);
    };
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(token)
        .map_err(|_| ApiError::BadRequest("Invalid page_token".to_string()))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| ApiError::BadRequest("Invalid page_token".to_string()))?;
    text.parse::<i64>()
        .map_err(|_| ApiError::BadRequest("Invalid page_token".to_string()))
        .and_then(|offset| {
            if offset < 0 {
                Err(ApiError::BadRequest("Invalid page_token".to_string()))
            } else {
                Ok(offset)
            }
        })
}

fn encode_token(offset: i64) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(offset.to_string())
}

/// One bounded, set-based statement. `$2` filters a single arc when present.
async fn load_groups(
    state: &Arc<AppState>,
    user_id: i32,
    arc_id: Option<i32>,
    offset: i64,
    limit: i32,
) -> Result<Vec<StoryArcGroup>, ApiError> {
    let connection = db::checkout(state).await?;
    let row = db::query_one_optional(
        state,
        connection,
        GROUPS_SQL,
        &[&user_id, &arc_id, &offset, &limit, &(MAX_MEMBERS_PER_ARC)],
    )
    .await?
    .ok_or_else(|| ApiError::Internal("Internal Server Error".to_string()))?;
    let payload: String = row.try_get(0).map_err(db::query_error)?;
    let wires: Vec<WireGroup> = serde_json::from_str(&payload).map_err(|error| {
        tracing::debug!(
            error_kind = crate::error_kind(&error),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Invalid story arc projection".to_string())
    })?;
    Ok(wires.into_iter().map(project_group).collect())
}

/// List owner-scoped ComicVine story arc groups.
#[utoipa::path(
    get,
    path = "/api/v2/storyArcGroups",
    tag = "storyArcGroups",
    operation_id = "list_story_arc_groups",
    description = "Owner-scoped ComicVine story arcs grouping confirmed owned issues, bounded and paginated.",
    params(StoryArcGroupListQuery),
    responses(
        (status = 200, description = "Story arc groups", body = StoryArcGroupList),
        (status = 400, description = "Invalid pagination"),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn list_story_arc_groups(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<StoryArcGroupListQuery>,
) -> Result<Json<StoryArcGroupList>, ApiError> {
    let page_size = query.page_size.unwrap_or(DEFAULT_PAGE_SIZE);
    if !(1..=MAX_PAGE_SIZE).contains(&page_size) {
        return Err(ApiError::BadRequest(format!(
            "page_size must be between 1 and {MAX_PAGE_SIZE}"
        )));
    }
    let offset = decode_token(query.page_token.as_deref())?;
    // Fetch one extra group so `next_page_token` is exact, never a guess.
    let mut groups =
        load_groups(&state, user.id(), None, offset, page_size.saturating_add(1)).await?;
    let more = groups.len() > page_size as usize;
    groups.truncate(page_size as usize);
    let next_page_token = more.then(|| encode_token(offset + page_size as i64));
    Ok(Json(StoryArcGroupList {
        groups,
        next_page_token,
    }))
}

fn confirmation_required(group: &StoryArcGroup) -> ApiError {
    ApiError::structured(
        StatusCode::UNPROCESSABLE_ENTITY,
        serde_json::json!({
            "code": "story_arc_creation_confirmation_required",
            "message": "Review the story arc preview and confirm creation explicitly",
            "comicvine_arc_id": group.comicvine_arc_id,
            "revision": group.revision,
            "order_known": group.order_known,
            "group": group,
        }),
    )
}

fn reviewed_order(
    group: &StoryArcGroup,
    issue_ids: Option<Vec<i32>>,
) -> Result<Vec<i32>, ApiError> {
    let owned: Vec<i32> = group
        .members
        .iter()
        .filter_map(|member| member.issue_id)
        .collect();
    if let Some(supplied) = issue_ids {
        let mut unique = std::collections::BTreeSet::new();
        if supplied.iter().any(|id| !unique.insert(*id)) {
            return Err(ApiError::structured(
                StatusCode::UNPROCESSABLE_ENTITY,
                serde_json::json!({
                    "code": "story_arc_reviewed_order_invalid",
                    "message": "issue_ids must be unique"
                }),
            ));
        }
        let expected: std::collections::BTreeSet<i32> = owned.iter().copied().collect();
        if unique != expected {
            return Err(ApiError::structured(
                StatusCode::UNPROCESSABLE_ENTITY,
                serde_json::json!({
                    "code": "story_arc_reviewed_order_invalid",
                    "message": "issue_ids must contain exactly the owned issues of this arc",
                    "owned_issue_ids": owned,
                }),
            ));
        }
        return Ok(supplied);
    }
    if group.order_known {
        return Ok(owned);
    }
    Err(ApiError::structured(
        StatusCode::UNPROCESSABLE_ENTITY,
        serde_json::json!({
            "code": "story_arc_reviewed_order_required",
            "message": "Provider metadata has no arc order; supply the reviewed issue_ids order",
            "owned_issue_ids": owned,
        }),
    ))
}

async fn lock_reader(tx: &Transaction<'_>, user_id: i32) -> Result<(), ApiError> {
    tx.execute(
        "SELECT pg_advisory_xact_lock($1,$2)",
        &[&QUEUE_LOCK_NAMESPACE, &user_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Create a Reading List from one explicitly reviewed story arc.
#[utoipa::path(
    post,
    path = "/api/v2/storyArcGroups:createReadingList",
    tag = "storyArcGroups",
    operation_id = "create_reading_list_from_story_arc",
    request_body = StoryArcReadingListCreate,
    description = "Explicitly reviewed creation of a canonical owned Reading List. No collection or history mutation.",
    responses(
        (status = 201, description = "Created Reading List", body = ReadingList),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Story arc not owned"),
        (status = 409, description = "Reviewed revision is stale or the reading graph would cycle"),
        (status = 422, description = "Confirmation, reviewed order or owned membership is missing or invalid"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn create_reading_list_from_story_arc(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<StoryArcReadingListCreate>,
) -> Result<(StatusCode, Json<ReadingList>), ApiError> {
    let arc_id = request.comicvine_arc_id;
    let mut groups = load_groups(&state, user.id(), Some(arc_id), 0, 2).await?;
    if groups.is_empty() {
        return Err(ApiError::NotFound("Story arc not found".to_string()));
    }
    let group = groups.remove(0);
    if !request.confirm {
        return Err(confirmation_required(&group));
    }
    if request.expected_revision != group.revision {
        return Err(ApiError::structured(
            StatusCode::CONFLICT,
            serde_json::json!({
                "code": "story_arc_revision_conflict",
                "message": "The story arc preview changed; review it again before creating",
                "current_revision": group.revision,
            }),
        ));
    }
    let reader_reviewed_order = request.issue_ids.is_some();
    let order = reviewed_order(&group, request.issue_ids)?;
    if order.is_empty() {
        return Err(ApiError::structured(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({
                "code": "story_arc_has_no_owned_issues",
                "message": "The story arc has no confirmed owned issues to add"
            }),
        ));
    }

    let default_name = format!("Story Arc: {}", group.name);
    let name = validate_name(request.name.as_deref().unwrap_or(&default_name))?;
    let mut connection = db::checkout(&state).await?;
    let mode = if let Some(mode) = request.mode.as_deref() {
        validate_mode(Some(mode))?
    } else {
        let pref = crate::preferences::default_reading_list_mode(&connection, user.id()).await?;
        validate_mode(Some(&pref))?
    };
    let order_source = if reader_reviewed_order {
        "this order was reviewed by the reader"
    } else {
        "this order uses the explicit numeric arc positions in confirmed metadata"
    };
    let description = request.description.or_else(|| {
        Some(format!(
            "Confirmed ComicVine arc {} with {} owned issue(s). Provider membership does not define reading order; {order_source}.",
            group.comicvine_arc_id,
            order.len()
        ))
    });
    let tx = connection
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    // The per-reader advisory lock is taken before any row lock, matching the
    // canonical Reading List writer order (#5398/#5419).
    lock_reader(&tx, user.id()).await?;

    let row = tx
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, description, mode, created_at, updated_at)
             VALUES ($1,$2,$3,$4,NOW(),NOW())
             RETURNING id, created_at::text, updated_at::text",
            &[&user.id(), &name, &description, &mode],
        )
        .await
        .map_err(db::query_error)?;
    let list_id: i32 = row.get(0);
    // Set-based insert: no per-issue round trip and no provider lookups.
    tx.execute(
        "INSERT INTO custom_cbl_entries
           (list_id, issue_id, position, created_at, is_checkpoint,
            checkpoint_target_issue_ids, gate, skipped)
         SELECT $1, member.issue_id, (member.ordinality - 1)::int, NOW(), false,
                '[]'::jsonb, 'none', false
         FROM unnest($2::int[]) WITH ORDINALITY AS member(issue_id, ordinality)",
        &[&list_id, &order.to_vec()],
    )
    .await
    .map_err(db::query_error)?;

    graph_preflight(&tx, user).await?;
    let entries = load_entries(&tx, list_id).await?;
    let warnings = vec![format!(
        "Story arc membership is not reading order; for {} owned issue(s), {order_source}.",
        order.len()
    )];
    let list = list_from_row(
        (
            list_id,
            name,
            description,
            mode,
            row.get(1),
            row.get(2),
            entries.len() as i32,
            0,
            None,
            None,
            None,
            None,
        ),
        user.id(),
        entries,
        warnings,
    );
    tx.commit().await.map_err(db::query_error)?;
    Ok((StatusCode::CREATED, Json(list)))
}

/// Canonical v2 domain contract for the two story-arc operations.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_story_arc_groups_docs, create_reading_list_from_story_arc_docs),
    components(schemas(
        StoryArcGroupListQuery,
        StoryArcGroupMember,
        StoryArcGroup,
        StoryArcGroupList,
        StoryArcReadingListCreate,
    )),
    modifiers(&StoryArcSecurityAddon)
)]
pub struct StoryArcGroupsApi;

struct StoryArcSecurityAddon;
impl utoipa::Modify for StoryArcSecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "HTTPBearer",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::Http::new(
                        utoipa::openapi::security::HttpAuthScheme::Bearer,
                    ),
                ),
            );
        }
    }
}

#[utoipa::path(
    get,
    path = "/api/v2/storyArcGroups",
    tag = "storyArcGroups",
    description = "Owner-scoped ComicVine story arcs grouping confirmed owned issues, bounded and paginated.",
    params(StoryArcGroupListQuery),
    responses(
        (status = 200, description = "Story arc groups", body = StoryArcGroupList),
        (status = 400, description = "Invalid pagination"),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_story_arc_groups_docs() {}

#[utoipa::path(
    post,
    path = "/api/v2/storyArcGroups:createReadingList",
    tag = "storyArcGroups",
    request_body = StoryArcReadingListCreate,
    description = "Explicitly reviewed creation of a canonical owned Reading List. No collection or history mutation.",
    responses(
        (status = 201, description = "Created Reading List", body = ReadingList),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Story arc not owned"),
        (status = 409, description = "Reviewed revision is stale or the reading graph would cycle"),
        (status = 422, description = "Confirmation, reviewed order or owned membership is missing or invalid"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn create_reading_list_from_story_arc_docs() {}
