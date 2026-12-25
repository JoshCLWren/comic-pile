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
use base64::Engine as _;

/// Build the page statement and its binds together so the cursor predicate,
/// the total order and the `LIMIT` stay provably in step.
fn list_statement(
    sort: ListSort,
    cursor: Option<&ListCursor>,
) -> (String, Vec<Option<String>>, Vec<Option<i64>>, Vec<Option<f64>>) {
    let headline: String = HEADLINE_ROLES
        .iter()
        .map(|role| format!("'{role}'"))
        .collect::<Vec<_>>()
        .join(",");
    let name_key = "(lower(display_name), creator_id::text)";
    let cursor_sql = match cursor {
        None => String::new(),
        Some(cursor) => {
            let name = "$11::text";
            let id = "$12::bigint::text";
            let name_seek = format!("{name_key} > ({name}, {id})");
            match sort {
                ListSort::Name => format!("AND {name_seek}"),
                ListSort::RatingsCount => format!(
                    "AND (ratings_count < $10::bigint
                         OR (ratings_count = $10::bigint AND {name_seek}))"
                ),
                ListSort::AverageRating => format!(
                    "AND (average_rating < $9::float8
                         OR (average_rating = $9::float8 AND
                             (ratings_count < $10::bigint
                              OR (ratings_count = $10::bigint AND {name_seek}))))"
                ),
            }
        }
    };
    let order_sql = match sort {
        ListSort::Name => format!("ORDER BY lower(display_name) ASC, creator_id::text ASC"),
        ListSort::RatingsCount => format!(
            "ORDER BY ratings_count DESC, lower(display_name) ASC, creator_id::text ASC"
        ),
        ListSort::AverageRating => format!(
            "ORDER BY average_rating DESC, ratings_count DESC,
 lower(display_name) ASC, creator_id::text ASC"
        ),
    };
    let sql = format!(
        "WITH live AS (
             SELECT i.id::bigint AS id, i.thread_id::bigint AS thread_id,
                    i.catalog_issue_id::bigint AS catalog_issue_id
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
             SELECT l.id, l.thread_id, COALESCE(i.identity_id, -l.id) AS grp
             FROM live l LEFT JOIN identity i ON i.issue_id = l.id),
         canonical AS (
             SELECT grp, MIN(id) AS canonical_id FROM groups GROUP BY grp),
         issue_rating AS (
             SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint AS issue_id,
                    ev.rating::float8 AS rating
             FROM events ev JOIN groups g ON g.id = ev.issue_id
             WHERE ev.type = 'rate' AND ev.issue_id IS NOT NULL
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
         manual AS (
             SELECT u.thread_id, u.creator_id, u.name, u.role
             FROM unnest($5::bigint[], $6::bigint[], $7::text[], $8::text[])
                  AS u(thread_id, creator_id, name, role)),
         credit_rows AS (
             SELECT g.grp, ce.comicvine_id::bigint AS creator_id,
                    entity.name AS name,
                    CASE lower(btrim(regexp_replace(ce.role, '\\s+', ' ', 'g')))
                         WHEN 'cover artist' THEN 'cover'
                         WHEN 'penciller' THEN 'penciler'
                         ELSE lower(btrim(regexp_replace(ce.role, '\\s+', ' ', 'g')))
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
             WHERE btrim(regexp_replace(ce.role, '\\s+', ' ', 'g')) <> ''
             UNION ALL
             SELECT g.grp, m2.creator_id, m2.name, m2.role
             FROM groups g
             JOIN manual m2 ON m2.thread_id = g.thread_id
             WHERE NOT EXISTS (SELECT 1 FROM issue_cv ic WHERE ic.id = g.id)),
         creator_rollup AS (
             SELECT creator_id, min(name) AS display_name,
                    array_agg(DISTINCT role) AS roles
             FROM credit_rows GROUP BY creator_id),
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
         filtered AS (
             SELECT creator_id, display_name, roles, ratings_count,
                    (rating_sum / ratings_count)::float8 AS average_rating
             FROM creator_stats
             WHERE ratings_count >= GREATEST(1, $3::bigint)
                   AND ($2::text IS NULL
                        OR strpos(lower(display_name), lower($2::text)) > 0)),
         numbered AS (SELECT *, count(*) OVER () AS total FROM filtered)
         SELECT display_name, roles, ratings_count, average_rating, creator_id, total
         FROM numbered
         WHERE TRUE {cursor_sql}
         {order_sql}
         LIMIT $4::bigint"
    );
    let search = search_value.map(str::to_owned);
    (sql, vec![search], Vec::new(), Vec::new())
}

/// Read one bounded page of the reader's creator list.
pub(super) async fn list_creators_page(
    state: &AppState,
    user_id: i32,
    search: Option<&str>,
    requested_sort: &str,
    limit: i64,
    min_ratings: i64,
    cursor_token: Option<&str>,
) -> Result<CreatorListResponse, ApiError> {
    let sort = ListSort::effective(requested_sort);
    let cursor = match cursor_token.map(str::trim).filter(|token| !token.is_empty()) {
        Some(token) => Some(ListCursor::decode(token, sort)?),
        None => None,
    };
    let connection = checkout(state).await?;
    let coverage = creators_v2_identity::load_coverage(&connection, user_id).await?;
    let manual_rows = load_manual_credit_rows(&*connection, user_id, None).await?;
    let (mut m_threads, mut m_creators, mut m_names, mut m_roles) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (thread_id, rows) in manual_rows {
        for credit in extract_manual_credits(&rows) {
            for role in credit.roles {
                m_threads.push(thread_id);
                m_creators.push(credit.external_id);
                m_names.push(credit.display_name.clone());
                m_roles.push(role);
            }
        }
    }
    let search_value = search.map(str::to_owned);
    let cursor_average = cursor.as_ref().and_then(|cursor| cursor.average);
    let cursor_count = cursor.as_ref().and_then(|cursor| cursor.count);
    let cursor_name = cursor.as_ref().map(|cursor| cursor.name.clone());
    let cursor_id = cursor.as_ref().map(|cursor| cursor.id);
    let (sql, search_param, count_param, average_param) = list_statement(sort, cursor.as_ref());
    let _ = search_param;
    let params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = vec![
        &user_id,
        &search_value,
        &min_ratings,
        &(limit + 1),
        &m_threads,
        &m_creators,
        &m_names,
        &m_roles,
        &cursor_average,
        &cursor_count,
        &cursor_name,
        &cursor_id,
    ];
    let rows = connection
        .query(&sql, &params)
        .await
        .map_err(query_error)?;
    let mut items: Vec<CreatorListItem> = Vec::new();
    let mut total = 0_i64;
    for row in &rows {
        let ratings_count: i64 = row.get(2);
        let average: f64 = row.get(3);
        total = row.get(5);
        let mut roles: Vec<String> = row.get::<_, Vec<String>>(1);
        roles.sort();
        roles.dedup();
        items.push(CreatorListItem {
            canonical_creator_key: format!("creator:{}", row.get::<_, i64>(4)),
            display_name: row.get(0),
            normalized_roles: roles,
            average_rating: Some(round2(average)),
            ratings_count,
        });
    }
    let has_more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = if has_more {
        let last = items.last().expect("a page with more rows has a row");
        Some(
            ListCursor {
                sort,
                average: sort == ListSort::AverageRating
                    .then(|| cursor_average_of(last, &rows))
                    .flatten(),
                count: matches!(sort, ListSort::RatingsCount | ListSort::AverageRating)
                    .then_some(last.ratings_count),
                name: last.display_name.to_lowercase(),
                id: parse_creator_key(&last.canonical_creator_key).unwrap_or(0),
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
        next_cursor,
        coverage,
    })
}

fn cursor_average_of(item: &CreatorListItem, rows: &[tokio_postgres::Row]) -> Option<f64> {
    rows.iter()
        .find(|row| row.get::<_, String>(0) == item.display_name)
        .and_then(|row| row.try_get::<_, f64>(3).ok())
}
