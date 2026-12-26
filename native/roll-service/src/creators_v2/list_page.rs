//! Keyset page reader for `GET /api/v2/creators` (#7606).
//!
//! The list used to load every owned issue, rating and credit into the process
//! and then slice `items[offset..]`. Sorting (`name`, `ratings_count`,
//! `average_rating`), filtering (`search`, `min_ratings`) and the page bound
//! now run in one set-based statement, so a response carries `limit + 1` rows
//! instead of the whole reader's creator set. The statement mirrors the
//! analytics snapshot it replaced: identity-group canonical election, rating
//! folding onto the canonical copy, typed ComicVine person credits with manual
//! thread credits as the fallback for issues without them, and headline-role
//! rated issues as the list population.

use super::page_cursor::{ListCursor, ListSort};
use super::*;
/// Build one page query. Every bind position is typed even on the first page
/// or for a sort that does not use all cursor components.
fn list_statement(sort: ListSort, legacy_offset: bool) -> String {
    // Rust split_whitespace's Unicode White_Space characters, kept explicit
    // here because manual IDs hash the normalized spelling case-sensitively.
    let whitespace = [
        9, 10, 11, 12, 13, 32, 133, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199,
        8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288,
    ]
    .iter()
    .map(|code| format!("chr({code})"))
    .collect::<Vec<_>>()
    .join(" || ");
    let normalized = |field: &str| {
        format!(
        "btrim(regexp_replace(translate({field}, {whitespace}, repeat(' ', 25)), ' +', ' ', 'g'))"
    )
    };
    let manual_name = normalized("mc.name");
    let manual_role = normalized("mc.role");
    let cv_role = normalized("ce.role");
    let offset_sql = if legacy_offset {
        // not-pagination: legacy offset only for clients older than keyset paging (#8058); remove with that rollout
        "OFFSET $9::bigint"
    } else {
        ""
    };
    let headline = HEADLINE_ROLES
        .iter()
        .map(|role| format!("'{role}'"))
        .collect::<Vec<_>>()
        .join(",");
    let name_key = "(name_key COLLATE \"C\", creator_id::text COLLATE \"C\")";
    let name_seek = format!("{name_key} > (cursor_name, cursor_id::text)");
    let seek = match sort {
        ListSort::Name => name_seek,
        ListSort::RatingsCount => format!(
            "ratings_count < cursor_count OR
            (ratings_count = cursor_count AND {name_seek})"
        ),
        ListSort::AverageRating => format!(
            "average_rating < cursor_average OR
            (average_rating = cursor_average AND
             (ratings_count < cursor_count OR
              (ratings_count = cursor_count AND {name_seek})))"
        ),
    };
    let order_sql = match sort {
        ListSort::Name => "ORDER BY name_key COLLATE \"C\", creator_id::text COLLATE \"C\"" ,
        ListSort::RatingsCount => "ORDER BY ratings_count DESC, name_key COLLATE \"C\", creator_id::text COLLATE \"C\"" ,
        ListSort::AverageRating => "ORDER BY average_rating DESC, ratings_count DESC, name_key COLLATE \"C\", creator_id::text COLLATE \"C\"" ,
    };
    format!(
        "WITH page_args AS (
             SELECT $5::float8 AS cursor_average, $6::bigint AS cursor_count,
                    $7::text AS cursor_name, $8::bigint AS cursor_id,
                    $9::bigint AS legacy_offset),
         live AS (
             SELECT i.id::bigint AS id, i.thread_id::bigint AS thread_id,
                    i.catalog_issue_id::bigint AS catalog_issue_id, i.status
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL),
         identity_evidence AS (
             SELECT m.issue_id::bigint AS issue_id,
                    m.external_identity_id::bigint AS identity_id
             FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             JOIN live l ON l.id = m.issue_id
             WHERE m.status = 'confirmed' AND e.provider = 'comicvine'
                   AND e.entity_type = 'issue'
             UNION ALL
             SELECT l.id, ci.canonical_external_identity_id::bigint
             FROM live l
             JOIN catalog_issues ci ON ci.id = l.catalog_issue_id
             JOIN external_identities e ON e.id = ci.canonical_external_identity_id
             WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'),
         identity AS (
             SELECT issue_id, MIN(identity_id) AS identity_id
             FROM identity_evidence GROUP BY issue_id),
         groups AS (
             SELECT l.id, l.thread_id, l.status, COALESCE(i.identity_id, -l.id) AS grp
             FROM live l LEFT JOIN identity i ON i.issue_id = l.id),
         canonical AS (
             SELECT grp, MIN(id) AS canonical_id FROM groups GROUP BY grp),
         issue_rating AS (
             SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint AS issue_id,
                    ev.rating::float8 AS rating
             FROM events ev JOIN groups g ON g.id = ev.issue_id
             WHERE ev.user_id = $1 AND ev.type = 'rate' AND ev.issue_id IS NOT NULL
                   AND ev.rating IS NOT NULL
                   AND ev.context->>'undone_by_snapshot_id' IS NULL
             ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC),
         group_rating AS (
             SELECT grp, rating FROM (
                 SELECT g.grp, ir.rating,
                        ROW_NUMBER() OVER (
                            PARTITION BY g.grp
                            ORDER BY (g.id = c.canonical_id) DESC, g.id ASC) AS rn
                 FROM groups g
                 JOIN canonical c ON c.grp = g.grp
                 JOIN issue_rating ir ON ir.issue_id = g.id) ranked
             WHERE rn = 1),
         issue_cv AS (
             SELECT DISTINCT g.id
             FROM groups g
             JOIN issue_external_identity_mappings m
               ON m.issue_id = g.id::integer AND m.status = 'confirmed'
             JOIN external_identities e
               ON e.id = m.external_identity_id AND e.provider = 'comicvine'
             JOIN comicvine_issue_entities ce
               ON ce.issue_external_identity_id = m.external_identity_id
              AND ce.kind = 'person'
             JOIN comicvine_entities entity
               ON entity.kind = ce.kind AND entity.comicvine_id = ce.comicvine_id),
         manual_rows AS (
             SELECT DISTINCT mc.thread_id, {manual_name} AS name,
                    CASE lower({manual_role})
                         WHEN 'cover artist' THEN 'cover'
                         WHEN 'penciller' THEN 'penciler'
                         ELSE nullif(lower({manual_role}), '') END AS role
             FROM thread_manual_credits mc
             WHERE mc.thread_id IN (SELECT thread_id::integer FROM live)
                   AND {manual_name} <> ''),
         -- Match manual_creator_id's SHA256 integer modulo exactly on the
         -- typed credit relation; only aggregate/page rows cross the DB seam.
         manual_hashes AS MATERIALIZED (
             SELECT DISTINCT name, sha256(convert_to(name, 'UTF8')) AS digest FROM manual_rows),
         manual_ids AS (
             SELECT h.name, (1000000000 + mod(sum(get_byte(h.digest, n)::numeric *
                          power(256::numeric, 31 - n)), 1000000000))::bigint AS creator_id
             FROM manual_hashes h CROSS JOIN generate_series(0,31) n GROUP BY h.name),
         manual AS (
             SELECT m.thread_id, k.creator_id, m.name, m.role
             FROM manual_rows m JOIN manual_ids k USING (name)),
         credit_rows AS (
             SELECT g.grp, ce.comicvine_id::bigint AS creator_id,
                    entity.name AS name,
                    CASE lower({cv_role})
                         WHEN 'cover artist' THEN 'cover'
                         WHEN 'penciller' THEN 'penciler'
                         ELSE nullif(lower({cv_role}), '')
                    END AS role
             FROM groups g
             JOIN issue_external_identity_mappings m
               ON m.issue_id = g.id::integer AND m.status = 'confirmed'
             JOIN external_identities e
               ON e.id = m.external_identity_id AND e.provider = 'comicvine'
             JOIN comicvine_issue_entities ce
               ON ce.issue_external_identity_id = m.external_identity_id
              AND ce.kind = 'person'
             JOIN comicvine_entities entity
               ON entity.kind = ce.kind AND entity.comicvine_id = ce.comicvine_id
             UNION ALL
             SELECT g.grp, m2.creator_id, m2.name, m2.role
             FROM groups g
             JOIN manual m2 ON m2.thread_id = g.thread_id
             WHERE NOT EXISTS (SELECT 1 FROM issue_cv ic WHERE ic.id = g.id)),
         group_read AS (
             SELECT grp, bool_or(status = 'read') AS is_read FROM groups GROUP BY grp),
         metadata AS (SELECT DISTINCT grp FROM credit_rows),
         classified AS (
             SELECT CASE WHEN r.is_read THEN 'read' ELSE g.status END AS status,
                    (gr.grp IS NOT NULL) AS rated, (m.grp IS NOT NULL) AS has_metadata
             FROM groups g JOIN canonical c ON g.id = c.canonical_id AND g.grp = c.grp
             JOIN group_read r ON r.grp = g.grp
             LEFT JOIN group_rating gr ON gr.grp = g.grp
             LEFT JOIN metadata m ON m.grp = g.grp),
         coverage AS (
             SELECT count(*) FILTER (WHERE rated) AS rated_total,
                    count(*) FILTER (WHERE rated AND has_metadata) AS rated_with,
                    count(*) FILTER (WHERE status = 'read' AND NOT rated) AS read_total,
                    count(*) FILTER (WHERE status = 'read' AND NOT rated AND has_metadata) AS read_with,
                    count(*) FILTER (WHERE status = 'unread') AS unread_total,
                    count(*) FILTER (WHERE status = 'unread' AND has_metadata) AS unread_with
             FROM classified),
         creator_rollup AS (
             SELECT cr.creator_id,
                    (array_agg(cr.name ORDER BY c.canonical_id, cr.name COLLATE \"C\"))[1] AS display_name,
                    coalesce(array_agg(DISTINCT cr.role) FILTER (WHERE cr.role IS NOT NULL),
                             ARRAY[]::text[]) AS roles
             FROM credit_rows cr JOIN canonical c ON c.grp = cr.grp GROUP BY cr.creator_id),
         rated_pairs AS (
             SELECT DISTINCT cr.grp, cr.creator_id
             FROM credit_rows cr
             JOIN group_rating gr ON gr.grp = cr.grp
             WHERE cr.role = ANY(ARRAY[{headline}])),
         creator_stats AS (
             SELECT p.creator_id, r.display_name, r.roles,
                    count(*)::bigint AS ratings_count,
                    sum(gr.rating)::float8 AS rating_sum
             FROM rated_pairs p
             JOIN group_rating gr ON gr.grp = p.grp
             JOIN creator_rollup r ON r.creator_id = p.creator_id
             GROUP BY p.creator_id, r.display_name, r.roles),
         means AS (
             SELECT creator_id, display_name, roles, ratings_count,
                    lower(display_name) AS name_key,
                    (rating_sum / ratings_count)::float8 AS mean
             FROM creator_stats
             WHERE ratings_count >= GREATEST(1, $3::bigint)
                   AND ($2::text IS NULL
                        OR strpos(lower(display_name), lower($2::text)) > 0)),
         -- The old list sorts its displayed Python-compatible rounded means.
         -- Inspect the positive binary64 fraction to avoid float multiplication
         -- drifting to an artificial decimal midpoint (e.g. 4.175).
         bits AS (
             SELECT *, ('x' || encode(float8send(mean), 'hex'))::bit(64)::bigint AS raw
             FROM means),
         scaled AS (
             SELECT *, (((raw & 4503599627370495) | 4503599627370496) * 100) AS numerator,
                    1::bigint << (1075 - ((raw >> 52) & 2047))::integer AS denominator
             FROM bits WHERE mean BETWEEN 0.5 AND 5.0),
         filtered AS (
             SELECT creator_id, display_name, roles, ratings_count, name_key,
                    (numerator / denominator + CASE WHEN
                       numerator % denominator * 2 > denominator OR
                       (numerator % denominator * 2 = denominator AND
                        numerator / denominator % 2 = 1)
                       THEN 1 ELSE 0 END)::float8 / 100 AS average_rating
             FROM scaled
             UNION ALL
             SELECT creator_id, display_name, roles, ratings_count, name_key, mean AS average_rating
             FROM means WHERE NOT (mean BETWEEN 0.5 AND 5.0)),
         total AS (SELECT count(*) AS total FROM filtered),
         page AS (
             SELECT f.* FROM filtered f CROSS JOIN page_args
             WHERE cursor_name IS NULL OR ({seek})
             {order_sql}
             LIMIT $4::bigint {offset_sql})
         SELECT display_name, roles, ratings_count, average_rating, creator_id, total.total, name_key,
                rated_total, rated_with, read_total, read_with, unread_total, unread_with
         FROM total CROSS JOIN coverage LEFT JOIN page ON TRUE
         {order_sql}"
    )
}

/// Read one bounded page of the reader's creator list.
pub(super) struct ListPageQuery<'a> {
    pub search: Option<&'a str>,
    pub requested_sort: &'a str,
    pub limit: i64,
    pub min_ratings: i64,
    pub cursor_token: Option<&'a str>,
    pub legacy_offset: i64,
}

pub(super) async fn list_creators_page(
    state: &AppState,
    user_id: i32,
    query: ListPageQuery<'_>,
) -> Result<CreatorListResponse, ApiError> {
    let ListPageQuery {
        search,
        requested_sort,
        limit,
        min_ratings,
        cursor_token,
        legacy_offset,
    } = query;
    let sort = ListSort::effective(requested_sort);
    let cursor = match cursor_token
        .map(str::trim)
        .filter(|token| !token.is_empty())
    {
        Some(token) => Some(ListCursor::decode(token, sort)?),
        None => None,
    };
    if cursor.as_ref().is_some_and(|cursor| {
        cursor.search.as_deref() != search || cursor.min_ratings != min_ratings
    }) {
        return Err(bad_request("creator list cursor does not match filters"));
    }
    let connection = checkout(state).await?;
    let search_value = search.map(str::to_owned);
    let cursor_average = cursor.as_ref().and_then(|cursor| cursor.average);
    let cursor_count = cursor.as_ref().and_then(|cursor| cursor.count);
    let cursor_name = cursor.as_ref().map(|cursor| cursor.name.clone());
    let cursor_id = cursor.as_ref().map(|cursor| cursor.id);
    let sql = list_statement(sort, legacy_offset > 0);
    let page_limit = limit + 1;
    let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = vec![
        &user_id,
        &search_value,
        &min_ratings,
        &page_limit,
        &cursor_average,
        &cursor_count,
        &cursor_name,
        &cursor_id,
        &legacy_offset,
    ];
    let rows = connection.query(&sql, &params).await.map_err(query_error)?;
    let mut items: Vec<CreatorListItem> = Vec::new();
    let total_row = rows
        .first()
        .ok_or_else(|| ApiError::Internal("creator page totals missing".into()))?;
    let total: i64 = total_row.try_get(5).map_err(query_error)?;
    let rated_total: i64 = total_row.try_get(7).map_err(query_error)?;
    let rated_with: i64 = total_row.try_get(8).map_err(query_error)?;
    let read_total: i64 = total_row.try_get(9).map_err(query_error)?;
    let read_with: i64 = total_row.try_get(10).map_err(query_error)?;
    let unread_total: i64 = total_row.try_get(11).map_err(query_error)?;
    let unread_with: i64 = total_row.try_get(12).map_err(query_error)?;
    let coverage = CreatorSummaryCoverage {
        rated_issues_total: rated_total,
        rated_issues_with_creator_metadata: rated_with,
        ratings_complete: rated_with >= rated_total,
        read_unrated_issues_total: read_total,
        read_unrated_issues_with_creator_metadata: read_with,
        read_unrated_complete: read_with >= read_total,
        unread_issues_total: unread_total,
        unread_issues_with_creator_metadata: unread_with,
        upcoming_complete: unread_with >= unread_total,
    };
    for row in &rows {
        let Some(creator_id): Option<i64> = row.try_get(4).map_err(query_error)? else {
            continue;
        };
        let ratings_count: i64 = row.try_get(2).map_err(query_error)?;
        let average: f64 = row.try_get(3).map_err(query_error)?;
        let mut roles: Vec<String> = row.try_get::<_, Vec<String>>(1).map_err(query_error)?;
        roles.sort();
        roles.dedup();
        items.push(CreatorListItem {
            canonical_creator_key: format!("creator:{creator_id}"),
            display_name: row.try_get(0).map_err(query_error)?,
            normalized_roles: roles,
            average_rating: Some(round2(average)),
            ratings_count,
        });
    }
    let has_more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = if has_more {
        let last = &rows[(limit - 1) as usize];
        let average: f64 = last.try_get(3).map_err(query_error)?;
        Some(
            ListCursor {
                sort,
                search: search.map(str::to_owned),
                min_ratings,
                average: (sort == ListSort::AverageRating).then_some(average),
                count: if matches!(sort, ListSort::RatingsCount | ListSort::AverageRating) {
                    Some(last.try_get(2).map_err(query_error)?)
                } else {
                    None
                },
                name: last.try_get(6).map_err(query_error)?,
                id: last.try_get(4).map_err(query_error)?,
            }
            .encode(),
        )
    } else {
        None
    };
    Ok(CreatorListResponse {
        items,
        total,
        limit,
        offset: legacy_offset,
        next_cursor,
        coverage,
    })
}
