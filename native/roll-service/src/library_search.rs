//! Owner-scoped ComicVine metadata facets and bounded owned-library search
//! (#5959).
//!
//! The facet vocabulary is derived from the *shared* `external_identities`
//! rows reachable only through the viewer's confirmed issue mappings. There
//! are no character/team/creator/story-arc identity rows: those values live as
//! credit references inside a confirmed issue identity's `metadata_json`.
//! Facets are therefore a read-only projection of durable provider metadata,
//! kept deliberately separate from the editable tag vocabulary.
//!
//! Both endpoints are read-only. Browsing filters never write an eligibility
//! row, so filtering the library or the Queue can never change Roll output.
//! Every request is answered by exactly one owner-scoped SQL statement: there
//! is no per-card provider call and no per-issue round trip.
//!
//! `GET /api/v2/library/facets` returns the distinct facet identities visible
//! to the viewer with an owned-issue count, plus the viewer-visible tag
//! vocabulary in its own group. A `q` filter narrows each group to relevant
//! suggestions instead of issuing a second request.
//!
//! `GET /api/v2/library/issueMatches` keyset-paginates owned issues (or only the
//! active Queue) by title/issue number, effective tags and any combination of
//! facet kinds. Several values in one facet group are OR-ed; different groups
//! are AND-ed. The returned cover URL is copied verbatim from provider
//! metadata — this module never rewrites or proxies a CDN URL.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::ToSchema;

#[cfg(test)]
mod contract_tests;
mod filters;
mod sql;

use filters::{encode_cursor, normalize_facets, normalize_search};
use sql::{FACETS_SQL, SEARCH_SQL};

/// Facet kinds published by this resource, in stable wire order.
pub const FACET_KINDS: [&str; 4] = ["character", "team", "creator", "story_arc"];
/// Tags are a separate group: they are editable, facets are not.
pub const TAG_KIND: &str = "tag";

/// Query contract for `GET /api/v2/library/facets`.
#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FacetsQuery {
    /// Case-insensitive literal suggestion filter over facet/tag names.
    pub q: Option<String>,
    /// Maximum values per group, clamped to `1..=50`.
    pub limit: Option<i64>,
}

/// Query contract for `GET /api/v2/library/issueMatches`.
#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// Case-insensitive literal substring over series title and issue number.
    pub q: Option<String>,
    /// `library` (every owned issue) or `queue` (active, queued series only).
    pub scope: Option<String>,
    /// Effective tag ids as a comma-separated list; values in this group are OR-ed.
    #[serde(default, rename = "tag")]
    pub tags: Option<String>,
    /// Comma-separated ComicVine character identity ids.
    #[serde(default)]
    pub character: Option<String>,
    /// Comma-separated ComicVine team identity ids.
    #[serde(default)]
    pub team: Option<String>,
    /// Comma-separated ComicVine creator identity ids.
    #[serde(default)]
    pub creator: Option<String>,
    /// Comma-separated ComicVine story arc identity ids.
    #[serde(default, rename = "story_arc")]
    pub story_arc: Option<String>,
    /// Maximum rows per page, clamped to `1..=100`.
    pub limit: Option<i64>,
    /// Opaque keyset continuation token.
    pub page_token: Option<String>,
}

/// One distinct facet identity or viewer-visible tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FacetValue {
    /// `character`, `team`, `creator`, `story_arc`, or `tag`.
    pub kind: String,
    /// Provider external id (or tag id as text) — the stable identity.
    pub value: String,
    /// Reader-facing label.
    pub name: String,
    /// Number of owned issues carrying this identity.
    pub count: i32,
}

/// A single facet group. Groups are always present, even when empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FacetGroup {
    pub kind: String,
    pub values: Vec<FacetValue>,
}

/// Response for `GET /api/v2/library/facets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FacetsResponse {
    pub groups: Vec<FacetGroup>,
    /// Echo of the applied suggestion filter, trimmed; `null` without one.
    #[schema(required = true)]
    pub query: Option<String>,
}

/// A tag attached to a search hit through direct assignment or inheritance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SearchTag {
    pub id: i32,
    pub name: String,
    pub scope: String,
}

/// A metadata facet reference attached to a search hit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SearchFacetRef {
    pub kind: String,
    pub value: String,
    pub name: String,
}

/// One owned issue returned by the bounded library/Queue search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LibrarySearchItem {
    pub issue_id: i32,
    pub thread_id: i32,
    pub thread_title: String,
    pub issue_number: String,
    pub status: String,
    pub position: i32,
    /// Provider CDN URL copied verbatim; `null` when metadata has no cover.
    pub image_url: Option<String>,
    /// Publisher persisted on the ComicVine volume matching this issue's
    /// confirmed provider volume id; `null` when that evidence is unconfirmed,
    /// missing, malformed or contradictory.
    pub publisher: Option<String>,
    /// Four-digit year of the confirmed ComicVine issue cover date; `null`
    /// when that date is missing or malformed. Never the store date, thread
    /// title or volume start year.
    pub cover_year: Option<i32>,
    pub effective_tags: Vec<SearchTag>,
    pub facets: Vec<SearchFacetRef>,
}

/// Response for `GET /api/v2/library/issueMatches`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LibrarySearchResponse {
    pub items: Vec<LibrarySearchItem>,
    /// `null` on the last page.
    #[schema(required = true)]
    pub next_page_token: Option<String>,
    /// Echo of the resolved scope (`library` or `queue`).
    pub scope: String,
}

/// `GET /api/v2/library/facets` — owner-scoped metadata and tag vocabulary.
#[utoipa::path(
    get,
    path = "/api/v2/library/facets",
    tag = "library",
    description = "Owner-scoped ComicVine metadata facets plus the viewer's editable tags, kept in separate groups. Read-only: browsing never changes Roll eligibility.",
    params(FacetsQuery),
    responses(
        (status = 200, description = "Owner-scoped metadata facet and tag vocabulary", body = FacetsResponse),
        (status = 400, description = "Invalid facet filter; a malformed query string is plain text", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn facets(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<FacetsQuery>,
) -> Result<Json<FacetsResponse>, ApiError> {
    let filters = normalize_facets(&query)?;
    let connection = db::checkout(&state).await?;
    let rows = connection
        .query(
            &*FACETS_SQL,
            &[&user.id(), &filters.pattern, &filters.limit],
        )
        .await
        .map_err(db::query_error)?;

    let mut groups: Vec<(&str, Vec<FacetValue>)> =
        FACET_KINDS.iter().map(|kind| (*kind, Vec::new())).collect();
    groups.push((TAG_KIND, Vec::new()));
    for row in &rows {
        let kind: String = row.get("kind");
        let value = FacetValue {
            kind: kind.clone(),
            value: row.get("value"),
            name: row.get("name"),
            count: row.get("count"),
        };
        if let Some((_, values)) = groups
            .iter_mut()
            .find(|(group_kind, _)| *group_kind == kind)
        {
            values.push(value);
        }
    }
    Ok(Json(FacetsResponse {
        groups: groups
            .into_iter()
            .map(|(kind, values)| FacetGroup {
                kind: kind.to_owned(),
                values,
            })
            .collect(),
        query: filters.trimmed_query,
    }))
}

/// `GET /api/v2/library/issueMatches` — bounded, owner-scoped library/Queue search.
#[utoipa::path(
    get,
    path = "/api/v2/library/issueMatches",
    tag = "library",
    description = "Bounded, owner-scoped library or Queue search by title, effective tags and ComicVine metadata facets. Values in one group are OR-ed; different groups are AND-ed.",
    params(SearchQuery),
    responses(
        (status = 200, description = "Bounded owner-scoped library page", body = LibrarySearchResponse),
        (status = 400, description = "Invalid filter or page token; a malformed query string is plain text", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn search(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<SearchQuery>,
) -> Result<Json<LibrarySearchResponse>, ApiError> {
    let filters = normalize_search(&query)?;
    // Fetch one extra row so a non-null continuation token is proven, not
    // guessed. The reader never sees the extra row.
    let fetch_limit = filters.limit + 1;
    let mut connection = db::checkout(&state).await?;
    // The planner prices this search far above its real cost, so PostgreSQL
    // would JIT-compile it on every request: about 1.1s of a 15ms page on a
    // production-sized library (#7729). `SET LOCAL` keeps the setting inside
    // this read transaction, so it never reaches the pooled connection.
    let transaction = connection
        .transaction()
        .await
        .map_err(db::query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(db::query_error)?;
    let rows = transaction
        .query(
            &*SEARCH_SQL,
            &[
                &user.id(),
                &filters.pattern,
                &filters.scope,
                &filters.tags,
                &filters.kinds,
                &filters.values,
                &filters.after_id,
                &fetch_limit,
            ],
        )
        .await
        .map_err(db::query_error)?;
    transaction.commit().await.map_err(db::query_error)?;

    let has_more = rows.len() > filters.limit as usize;
    let items: Vec<LibrarySearchItem> = rows
        .iter()
        .take(filters.limit as usize)
        .map(|row| LibrarySearchItem {
            issue_id: row.get("id"),
            thread_id: row.get("thread_id"),
            thread_title: row.get("thread_title"),
            issue_number: row.get("issue_number"),
            status: row.get("status"),
            position: row.get("position"),
            image_url: row.get("image_url"),
            publisher: row.get("publisher"),
            cover_year: row.get("cover_year"),
            effective_tags: serde_json::from_value(row.get("tags_json")).unwrap_or_default(),
            facets: serde_json::from_value(row.get("facets_json")).unwrap_or_default(),
        })
        .collect();
    let next_page_token = if has_more && !items.is_empty() {
        Some(encode_cursor(items[items.len() - 1].issue_id))
    } else {
        None
    };
    Ok(Json(LibrarySearchResponse {
        items,
        next_page_token,
        scope: filters.scope,
    }))
}

/// Register both reads from their handlers (#6763).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(facets))
        .routes(utoipa_axum::routes!(search))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facet_groups_always_publish_every_kind_and_tags_separately() {
        assert_eq!(FACET_KINDS.len(), 4);
        assert!(!FACET_KINDS.contains(&TAG_KIND));
    }

    #[test]
    fn search_contract_publishes_nullable_publishing_display() {
        let document = serde_json::to_value(crate::openapi::canonical_openapi()).unwrap();
        let schema = &document["components"]["schemas"]["LibrarySearchItem"];
        let properties = schema["properties"].as_object().unwrap();
        for name in ["publisher", "cover_year"] {
            let property = properties
                .get(name)
                .unwrap_or_else(|| panic!("missing {name} property"));
            assert!(
                property["description"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty()),
                "{name} must be documented in the contract"
            );
            assert!(
                !property.is_null(),
                "{name} must publish a schema, not an empty placeholder"
            );
        }
        let required: Vec<&str> = schema["required"]
            .as_array()
            .map(|items| items.iter().filter_map(serde_json::Value::as_str).collect())
            .unwrap_or_default();
        for name in ["publisher", "cover_year"] {
            assert!(
                !required.contains(&name),
                "{name} must stay nullable rather than required"
            );
        }
    }
}
