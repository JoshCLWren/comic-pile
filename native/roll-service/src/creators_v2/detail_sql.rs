//! The one set-based statement behind `GET /api/v2/creators/{creator_key}` (#8385).
//!
//! The route used to load every issue, credit and rating of every series the
//! creator appears in and fold them in Rust, so the bytes read grew with the
//! creator's library (822 KB in production). This statement does the same fold
//! inside PostgreSQL and returns one JSON document holding only compact
//! aggregates and the requested page rows.
//!
//! The rules mirror `load_library` and `creators_v2_identity::apply`, which the
//! other creator routes still use: provider credits win over manual credits per
//! issue, live copies of one ComicVine issue fold onto the lowest issue id, and
//! the canonical copy's rating wins before the lowest rated copy's.

use super::{manual_candidate_threads_sql, manual_creator_id_sql, normalized_sql_field};
use super::candidate_identity_threads_sql;

/// A credit role normalized exactly as `normalize_manual_role` does it; a
/// credit without a usable role is NULL.
fn normalized_role_sql(field: &str) -> String {
    let lowered = format!("lower({})", normalized_sql_field(field));
    format!(
        "nullif(CASE {lowered} WHEN 'cover artist' THEN 'cover' \
         WHEN 'penciller' THEN 'penciler' ELSE {lowered} END, '')"
    )
}

/// One issue row of a lane: the columns `IssueTuple` decodes.
const ISSUE_TUPLE: &str = "json_build_array(q.id, q.thread_id, q.title, q.issue_number, q.status,
    to_json(q.roles), q.rating, q.rated_at, q.queue_position, q.position)";

/// Every attributed issue fold, up to the `att` relation (one row per comic
/// credited to the creator). Parameters `$1` user, `$2` wanted creator ids,
/// `$3` creator id, `$4` headline roles.
fn attributed_ctes() -> String {
    let identity_threads = candidate_identity_threads_sql();
    let manual_threads = manual_candidate_threads_sql();
    let manual_name = normalized_sql_field("mc.name");
    let manual_id = manual_creator_id_sql("d.digest");
    let role = normalized_role_sql("mine.role");
    format!(
        "WITH cand AS MATERIALIZED (
             SELECT a.thread_id::int AS thread_id FROM ({identity_threads}) a
             UNION
             SELECT b.thread_id::int FROM ({manual_threads}) b),
         live AS MATERIALIZED (
             SELECT i.id, i.status::text AS status, i.thread_id, i.catalog_issue_id
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
                   AND i.thread_id IN (SELECT thread_id FROM cand)),
         mine_provider AS MATERIALIZED (
             SELECT i.id AS issue_id, ce.role
             FROM comicvine_issue_entities ce
             JOIN issue_external_identity_mappings m
                  ON m.external_identity_id = ce.issue_external_identity_id
             JOIN external_identities e ON e.id = m.external_identity_id
             JOIN issues i ON i.id = m.issue_id
             JOIN threads t ON t.id = i.thread_id
             WHERE ce.kind = 'person' AND ce.comicvine_id = $3::bigint
               AND m.status = 'confirmed' AND e.provider = 'comicvine'
               AND t.user_id = $1 AND i.merged_into_issue_id IS NULL
               AND i.thread_id IN (SELECT thread_id FROM cand)),
         manual AS MATERIALIZED (
             SELECT mc.thread_id, {manual_name} AS name, mc.role
             FROM public.thread_manual_credits mc
             WHERE mc.thread_id IN (SELECT thread_id FROM cand)),
         manual_threads AS (SELECT DISTINCT thread_id FROM manual WHERE name <> ''),
         provider_has AS (
             SELECT DISTINCT l.id AS issue_id
             FROM live l
             JOIN issue_external_identity_mappings m ON m.issue_id = l.id
             JOIN external_identities e ON e.id = m.external_identity_id
             JOIN comicvine_issue_entities ce
                  ON ce.issue_external_identity_id = m.external_identity_id
                 AND ce.kind = 'person'
             WHERE m.status = 'confirmed' AND e.provider = 'comicvine'),
         mine_names AS MATERIALIZED (
             SELECT d.name
             FROM (SELECT n.name, sha256(convert_to(n.name, 'UTF8')) AS digest
                   FROM (SELECT DISTINCT name FROM manual WHERE name <> '') n
                   WHERE $3::bigint >= 1000000000) d
             WHERE {manual_id} = $3::bigint),
         mine AS (
             SELECT p.issue_id, p.role, false AS from_manual
             FROM mine_provider p
             UNION ALL
             SELECT l.id, m.role, true
             FROM live l
             JOIN manual m ON m.thread_id = l.thread_id
             JOIN mine_names n ON n.name = m.name
             WHERE NOT EXISTS (
                 SELECT 1
                 FROM issue_external_identity_mappings mp
                 JOIN external_identities e ON e.id = mp.external_identity_id
                 JOIN comicvine_issue_entities ce
                      ON ce.issue_external_identity_id = mp.external_identity_id
                     AND ce.kind = 'person'
                 WHERE mp.issue_id = l.id
                   AND mp.status = 'confirmed' AND e.provider = 'comicvine')),
         identity AS (
             SELECT issue_id, MIN(identity_id) AS identity_id
             FROM (SELECT l.id AS issue_id, m.external_identity_id::bigint AS identity_id
                   FROM live l
                   JOIN issue_external_identity_mappings m ON m.issue_id = l.id
                   JOIN external_identities e ON e.id = m.external_identity_id
                   WHERE m.status = 'confirmed' AND e.provider = 'comicvine'
                         AND e.entity_type = 'issue'
                   UNION ALL
                   SELECT l.id, ci.canonical_external_identity_id::bigint
                   FROM live l
                   JOIN catalog_issues ci ON ci.id = l.catalog_issue_id
                   JOIN external_identities e ON e.id = ci.canonical_external_identity_id
                   WHERE e.provider = 'comicvine' AND e.entity_type = 'issue') evidence
             GROUP BY issue_id),
         keyed AS (
             SELECT l.id, l.status, l.thread_id,
                    COALESCE(i.identity_id, -(l.id::bigint)) AS grp,
                    (w.issue_id IS NOT NULL OR mt.thread_id IS NOT NULL) AS has_meta
             FROM live l
             LEFT JOIN identity i ON i.issue_id = l.id
             LEFT JOIN provider_has w ON w.issue_id = l.id
             LEFT JOIN manual_threads mt ON mt.thread_id = l.thread_id),
         grouped AS MATERIALIZED (
             SELECT k.id, k.status, k.thread_id,
                    MIN(k.id) OVER (PARTITION BY k.grp) AS canonical_id,
                    bool_or(k.status = 'read') OVER (PARTITION BY k.grp) AS any_read,
                    bool_or(k.has_meta) OVER (PARTITION BY k.grp) AS group_meta
             FROM keyed k),
         thread_meta AS (
             SELECT thread_id, bool_and(group_meta) AS complete
             FROM grouped WHERE id = canonical_id GROUP BY thread_id),
         credited AS (
             SELECT g.canonical_id AS id,
                    array_remove(array_agg(DISTINCT {role}), NULL) AS roles
             FROM mine JOIN grouped g ON g.id = mine.issue_id
             GROUP BY g.canonical_id),
         latest_rating AS (
             SELECT DISTINCT ON (ev.issue_id) ev.issue_id, ev.rating, ev.timestamp
             FROM events ev JOIN live l ON l.id = ev.issue_id
             WHERE ev.user_id = $1 AND ev.type = 'rate' AND ev.rating IS NOT NULL
                   AND ev.undone_by_snapshot_id IS NULL
             ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC),
         group_rating AS (
             SELECT DISTINCT ON (g.canonical_id) g.canonical_id,
                    r.rating::float8 AS rating, r.timestamp AS rated_at
             FROM grouped g JOIN latest_rating r ON r.issue_id = g.id
             ORDER BY g.canonical_id, (g.id <> g.canonical_id), g.id),
         att AS MATERIALIZED (
             SELECT c.id::bigint AS id, g.thread_id::bigint AS thread_id,
                    t.title::text AS title, t.queue_position::bigint AS queue_position,
                    i.position::bigint AS position, i.issue_number::text AS issue_number,
                    CASE WHEN g.any_read THEN 'read' ELSE g.status END AS status,
                    r.rating,
                    (extract(epoch FROM r.rated_at) * 1000000)::bigint AS rated_at,
                    c.roles,
                    c.roles && $4::text[] AS headline
             FROM credited c
             JOIN grouped g ON g.id = c.id
             JOIN issues i ON i.id = c.id
             JOIN threads t ON t.id = g.thread_id
             LEFT JOIN group_rating r ON r.canonical_id = c.id)"
    )
}

/// The whole detail statement. On top of the parameters of [`attributed_ctes`]:
/// `$5` minimum series sample, `$6` individual issue limit, `$7` page size plus
/// one, `$8` legacy offset, `$9`..`$12` series lane (open, rated count, title,
/// thread id), `$13`/`$14` rated lane (open, last id), `$15`/`$16`
/// read-unrated lane (open, last id), `$17`..`$20` upcoming lane (open, queue
/// position, position, id).
pub(super) fn detail_sql() -> String {
    let ctes = attributed_ctes();
    // not-pagination: legacy offset only for clients older than keyset paging (#8058); remove with that rollout
    let legacy_offset = "OFFSET $8::bigint";
    format!(
        "{ctes},
         role_rows AS (
             SELECT a.id, a.thread_id, a.rating, role
             FROM att a CROSS JOIN LATERAL unnest(a.roles) AS role),
         series_roles AS (
             SELECT thread_id, array_agg(DISTINCT role) AS roles
             FROM role_rows GROUP BY thread_id),
         series AS MATERIALIZED (
             SELECT a.thread_id, a.title, count(a.rating) AS rated,
                    sum(a.rating ORDER BY a.id) AS total,
                    min(a.rating) AS lowest, max(a.rating) AS highest,
                    count(*) FILTER (WHERE a.status = 'unread') AS unread,
                    count(*) FILTER (WHERE a.status = 'read' AND a.rating IS NULL)
                        AS read_unrated,
                    tm.complete
             FROM att a JOIN thread_meta tm ON tm.thread_id = a.thread_id
             GROUP BY a.thread_id, a.title, tm.complete
             HAVING count(a.rating) > 0),
         series_page AS (
             SELECT s.* FROM series s
             WHERE $10::bigint IS NULL OR s.rated < $10::bigint
                   OR (s.rated = $10::bigint
                       AND (lower(s.title) COLLATE \"C\", s.title COLLATE \"C\", s.thread_id)
                           > (lower($11::text) COLLATE \"C\", $11::text COLLATE \"C\",
                              $12::bigint))
             ORDER BY s.rated DESC, lower(s.title) COLLATE \"C\", s.title COLLATE \"C\",
                      s.thread_id
             {legacy_offset} LIMIT CASE WHEN $9::bool THEN $7::bigint ELSE 0 END),
         headline_series AS MATERIALIZED (
             SELECT s.thread_id, s.title, count(*) AS rated,
                    sum(a.rating ORDER BY a.id) AS total,
                    min(a.rating) AS lowest, max(a.rating) AS highest,
                    sum(a.rating ORDER BY a.id) / count(*) AS average
             FROM att a JOIN series s ON s.thread_id = a.thread_id
             WHERE s.complete AND a.headline AND a.rating IS NOT NULL
             GROUP BY s.thread_id, s.title
             HAVING count(*) >= $5::bigint),
         -- Only rows that can win after two-decimal rounding cross the wire:
         -- the first series id of each distinct mean next to either extreme,
         -- and the most rated series. Rust applies the exact rounding.
         picks AS (
             (SELECT DISTINCT ON (h.average) h.* FROM headline_series h
              WHERE h.average >= (SELECT max(average) FROM headline_series) - 0.02
              ORDER BY h.average, h.thread_id::text COLLATE \"C\")
             UNION
             (SELECT DISTINCT ON (h.average) h.* FROM headline_series h
              WHERE h.average <= (SELECT min(average) FROM headline_series) + 0.02
              ORDER BY h.average, h.thread_id::text COLLATE \"C\")
             UNION
             (SELECT h.* FROM headline_series h
              ORDER BY h.rated DESC, h.thread_id::text COLLATE \"C\" LIMIT 1)),
         headline_rated AS (SELECT * FROM att WHERE headline AND rating IS NOT NULL),
         highest AS (
             SELECT * FROM headline_rated
             ORDER BY rating DESC, thread_id, id LIMIT $6::bigint),
         lowest AS (
             SELECT * FROM headline_rated h
             WHERE NOT EXISTS (SELECT 1 FROM highest x WHERE x.id = h.id)
             ORDER BY rating, thread_id, id LIMIT $6::bigint),
         rated_lane AS (
             SELECT * FROM headline_rated
             WHERE $14::bigint IS NULL OR id < $14::bigint
             ORDER BY id DESC
             {legacy_offset} LIMIT CASE WHEN $13::bool THEN $7::bigint ELSE 0 END),
         read_lane AS (
             SELECT * FROM att
             WHERE status = 'read' AND rating IS NULL
                   AND ($16::bigint IS NULL OR id < $16::bigint)
             ORDER BY id DESC
             {legacy_offset} LIMIT CASE WHEN $15::bool THEN $7::bigint ELSE 0 END),
         upcoming_lane AS (
             SELECT * FROM att
             WHERE status = 'unread' AND rating IS NULL
                   AND ($18::bigint IS NULL
                        OR (queue_position, position, id)
                           > ($18::bigint, $19::bigint, $20::bigint))
             ORDER BY queue_position, position, id
             {legacy_offset} LIMIT CASE WHEN $17::bool THEN $7::bigint ELSE 0 END)
         SELECT json_build_object(
             'attributed', (SELECT count(*) FROM att),
             'provider_name', (SELECT entity.name FROM comicvine_entities entity
                 WHERE entity.kind = 'person' AND entity.comicvine_id = $3::bigint
                   AND EXISTS (SELECT 1 FROM mine WHERE NOT from_manual)),
             'manual_name', (SELECT min(name COLLATE \"C\") FROM mine_names),
             'read_unrated', (SELECT count(*) FROM att
                 WHERE status = 'read' AND rating IS NULL),
             'upcoming', (SELECT count(*) FROM att
                 WHERE status = 'unread' AND rating IS NULL),
             'headline_total', (SELECT sum(rating ORDER BY id) FROM headline_rated),
             'headline_counts', (SELECT coalesce(json_agg(
                     json_build_array(h.rating, h.n) ORDER BY h.rating), '[]')
                 FROM (SELECT rating, count(*) AS n FROM headline_rated
                       GROUP BY rating) h),
             'roles', (SELECT coalesce(json_agg(
                     json_build_array(r.role, r.issues, r.rated, r.total)), '[]')
                 FROM (SELECT role, count(*) AS issues, count(rating) AS rated,
                              sum(rating ORDER BY id) AS total
                       FROM role_rows GROUP BY role) r),
             'series_total', (SELECT count(*) FROM series),
             'series', (SELECT coalesce(json_agg(json_build_array(
                     s.thread_id, s.title, s.rated, s.total, s.lowest, s.highest,
                     to_json(coalesce(sr.roles, '{{}}')), s.unread, s.read_unrated,
                     s.complete)
                     ORDER BY s.rated DESC, lower(s.title) COLLATE \"C\",
                              s.title COLLATE \"C\", s.thread_id), '[]')
                 FROM series_page s
                 LEFT JOIN series_roles sr ON sr.thread_id = s.thread_id),
             'incomplete_series', (SELECT count(*) FROM series WHERE NOT complete),
             'sample_incomplete', (SELECT EXISTS (SELECT 1 FROM series
                 WHERE rated >= $5::bigint AND NOT complete)),
             'sample_sized', (SELECT EXISTS (SELECT 1 FROM series WHERE rated >= $5::bigint)),
             'picks', (SELECT coalesce(json_agg(json_build_array(
                     p.thread_id, p.title, p.rated, p.total, p.lowest, p.highest,
                     to_json(coalesce(sr.roles, '{{}}')))), '[]')
                 FROM picks p LEFT JOIN series_roles sr ON sr.thread_id = p.thread_id),
             'highest', (SELECT coalesce(json_agg({ISSUE_TUPLE}
                     ORDER BY q.rating DESC, q.thread_id, q.id), '[]') FROM highest q),
             'lowest', (SELECT coalesce(json_agg({ISSUE_TUPLE}
                     ORDER BY q.rating, q.thread_id, q.id), '[]') FROM lowest q),
             'rated', (SELECT coalesce(json_agg({ISSUE_TUPLE}
                     ORDER BY q.id DESC), '[]') FROM rated_lane q),
             'read', (SELECT coalesce(json_agg({ISSUE_TUPLE}
                     ORDER BY q.id DESC), '[]') FROM read_lane q),
             'next_up', (SELECT coalesce(json_agg({ISSUE_TUPLE}
                     ORDER BY q.queue_position, q.position, q.id), '[]')
                 FROM upcoming_lane q)
         )::text"
    )
}
