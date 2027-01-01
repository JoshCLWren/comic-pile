//! Set-based SQL for the creator showcase (#8355).
//!
//! Every statement here runs inside one request-local transaction after
//! [`super::showcase_functions::TEMP_FUNCTIONS_SQL`] was registered; nothing
//! persists past commit. The fold CTE chain produces `showcase_pairs`, one
//! row per (canonical issue, credited creator) pair plus one synthetic row
//! per uncredited issue, with the identity-deduped (#6241) canonical issue,
//! the folded latest effective rating (#7223 semantics) and the normalized
//! role union. All downstream reads are bounded operations over that temp
//! table, so the wire carries only the requested page.
//!
//! `$1` is the reader's `users.id`. The creation statements are built once
//! per request; statements distributed over the page reference only temp
//! tables and parameters, never re-scan the base tables.

/// The fold's storage: one temp table with every (canonical issue, credit)
/// pair plus one uncredited row per canonical issue. Created empty per
/// request, filled by [`FOLD_PAIRS_INSERT`]; `ON COMMIT DROP` keeps nothing
/// past the request's transaction.
pub(super) const FOLD_PAIRS_DDL: &str = r#"
CREATE TEMP TABLE showcase_pairs (
    issue_id     bigint,
    thread_id    bigint,
    issue_number text,
    thread_title text,
    status       text,
    rating       double precision,
    creator_id   bigint,
    display_name text,
    roles        text[]
) ON COMMIT DROP
"#;

/// The fold fill: live issues only (`merged_into_issue_id IS NULL`),
/// ownership via `threads.user_id`, confirmed ComicVine mappings plus
/// shared-catalog evidence, identity groups folded to their oldest live
/// copy — the exact dedupe rule the library loader applies (#6241, #7630).
/// `$1` is the reader's `users.id`.
pub(super) const FOLD_PAIRS_INSERT: &str = r#"
WITH live AS (
  SELECT i.id::bigint AS id, i.issue_number, t.title AS thread_title, t.id::bigint AS thread_id,
         i.status, i.catalog_issue_id::bigint
  FROM issues i JOIN threads t ON t.id = i.thread_id
  WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
),
identity_evidence AS (
  SELECT m.issue_id::bigint AS issue_id, m.external_identity_id::bigint AS identity_id
  FROM issue_external_identity_mappings m
  JOIN external_identities e ON e.id = m.external_identity_id
  JOIN live l ON l.id = m.issue_id
  WHERE m.status = 'confirmed' AND e.provider = 'comicvine' AND e.entity_type = 'issue'
  UNION ALL
  SELECT l.id, ci.canonical_external_identity_id::bigint
  FROM live l
  JOIN catalog_issues ci ON ci.id = l.catalog_issue_id
  JOIN external_identities e ON e.id = ci.canonical_external_identity_id
  WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
),
identity AS (SELECT issue_id, MIN(identity_id) AS identity_id FROM identity_evidence GROUP BY issue_id),
groups AS (
  SELECT l.id, COALESCE(i.identity_id, -l.id) AS grp
  FROM live l LEFT JOIN identity i ON i.issue_id = l.id
),
canonical AS (SELECT grp, MIN(id) AS canonical_id FROM groups GROUP BY grp),
group_status AS (
  SELECT g.grp, bool_or(l.status = 'read') AS any_read
  FROM groups g JOIN live l ON l.id = g.id
  GROUP BY g.grp
),
canonical_issues AS (
  SELECT c.grp, c.canonical_id,
         CASE WHEN gs.any_read THEN 'read' ELSE l.status END AS status,
         l.issue_number, l.thread_title, l.thread_id
  FROM canonical c
  JOIN live l ON l.id = c.canonical_id
  JOIN group_status gs ON gs.grp = c.grp
),
latest_rating AS (
  SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint AS issue_id, ev.rating
  FROM events ev
  JOIN live l ON l.id = ev.issue_id::bigint
  WHERE ev.type = 'rate' AND ev.rating IS NOT NULL AND ev.undone_by_snapshot_id IS NULL
    AND ev.user_id = $1
  ORDER BY ev.issue_id, ev."timestamp" DESC, ev.id DESC
),
folded_rating AS (
  SELECT DISTINCT ON (g.grp) g.grp, lr.rating
  FROM latest_rating lr
  JOIN groups g ON g.id = lr.issue_id
  JOIN canonical c ON c.grp = g.grp
  ORDER BY g.grp, (g.id = c.canonical_id) DESC, g.id
),
roles_raw AS (
  SELECT r.issue_id, ce.comicvine_id AS ext_id, entity.name AS display_name,
         showcase_norm_role(ce.role) AS role
  FROM (
    SELECT DISTINCT l.id AS issue_id, m.external_identity_id::bigint
    FROM live l
    JOIN issue_external_identity_mappings m ON m.issue_id = l.id::integer
    JOIN external_identities e ON e.id = m.external_identity_id
    WHERE m.status = 'confirmed' AND e.provider = 'comicvine'
  ) r
  JOIN comicvine_issue_entities ce ON ce.issue_external_identity_id = r.external_identity_id::integer AND ce.kind = 'person'
  JOIN comicvine_entities entity ON entity.kind = ce.kind AND entity.comicvine_id = ce.comicvine_id
),
typed_credits AS (
  SELECT issue_id, ext_id, min(display_name) AS display_name,
         coalesce(array_agg(DISTINCT role ORDER BY role) FILTER (WHERE role IS NOT NULL), '{}') AS roles
  FROM roles_raw
  GROUP BY issue_id, ext_id
),
manual_rows AS (
  SELECT mc.thread_id::bigint AS thread_id, mc."position",
         NULLIF(regexp_replace(btrim(mc.name), '\s+', ' ', 'g'), '') AS norm_name,
         showcase_norm_role(mc.role) AS norm_role
  FROM public.thread_manual_credits mc
  JOIN public.threads t ON t.id = mc.thread_id
  WHERE t.user_id = $1
),
manual_per_thread AS (
  SELECT thread_id, norm_name,
         coalesce(array_agg(DISTINCT norm_role ORDER BY norm_role) FILTER (WHERE norm_role IS NOT NULL), '{}') AS roles
  FROM manual_rows
  WHERE norm_name IS NOT NULL
  GROUP BY thread_id, norm_name
),
manual_credits AS (
  SELECT l.id AS issue_id, showcase_manual_creator_id(m.norm_name) AS ext_id,
         m.norm_name AS display_name, m.roles
  FROM live l JOIN manual_per_thread m ON m.thread_id = l.thread_id
  WHERE NOT EXISTS (SELECT 1 FROM typed_credits t0 WHERE t0.issue_id = l.id)
),
credit_source AS (
  SELECT issue_id, ext_id, display_name, roles FROM typed_credits
  UNION ALL
  SELECT issue_id, ext_id, display_name, roles FROM manual_credits
),
folded_roles AS (
  SELECT g.grp, cf.ext_id, r AS role
  FROM credit_source cf JOIN groups g ON g.id = cf.issue_id
  CROSS JOIN LATERAL unnest(cf.roles) AS r
),
real_pairs AS (
  SELECT ci.canonical_id AS issue_id, ci.thread_id, ci.issue_number, ci.thread_title, ci.status,
         fr.rating, cf.ext_id AS creator_id, min(cf.display_name) AS display_name,
         coalesce(fr2.roles, '{}') AS roles
  FROM credit_source cf
  JOIN groups g ON g.id = cf.issue_id
  JOIN canonical_issues ci ON ci.grp = g.grp
  LEFT JOIN folded_rating fr ON fr.grp = g.grp
  LEFT JOIN (SELECT grp, ext_id, array_agg(DISTINCT role ORDER BY role) AS roles
             FROM folded_roles GROUP BY grp, ext_id) fr2
    ON fr2.grp = g.grp AND fr2.ext_id = cf.ext_id
  GROUP BY ci.canonical_id, ci.thread_id, ci.issue_number, ci.thread_title, ci.status,
           fr.rating, cf.ext_id, fr2.roles
),
all_pairs AS (
  SELECT issue_id, thread_id, issue_number, thread_title, status, rating,
         creator_id, display_name, roles
  FROM real_pairs
  UNION ALL
  SELECT ci.canonical_id, ci.thread_id, ci.issue_number, ci.thread_title, ci.status, fr.rating,
         NULL, NULL, NULL
  FROM canonical_issues ci
  LEFT JOIN folded_rating fr ON fr.grp = ci.grp
  WHERE NOT EXISTS (SELECT 1 FROM real_pairs rp WHERE rp.issue_id = ci.canonical_id)
)
INSERT INTO showcase_pairs
SELECT issue_id, thread_id, issue_number, thread_title, status, rating,
       creator_id, display_name, roles
FROM all_pairs
"#;

/// One stored cover per qualifying issue, elected exactly as `load_covers`
/// elects them (confirmed mapping wins, newest first). Temp table; the inner
/// query is scoped to issues that can reach a scene (exhibiting, rated).
pub(super) const COVERS_CREATE_SQL: &str = r#"
CREATE TEMP TABLE showcase_covers (issue_id bigint, cover_url text) ON COMMIT DROP
AS
SELECT DISTINCT ON (i.id) i.id::bigint AS issue_id, cv.cover_image_url AS cover_url
FROM issues i
JOIN (SELECT DISTINCT issue_id FROM showcase_pairs
      WHERE roles && ARRAY['writer','artist','penciler','inker','colorist','letterer','cover']
        AND rating IS NOT NULL) q ON q.issue_id = i.id::bigint
JOIN issue_external_identity_mappings m ON m.issue_id = i.id
JOIN external_identities e ON e.id = m.external_identity_id
LEFT JOIN comicvine_issues cv ON cv.external_identity_id = e.id
WHERE m.status = 'confirmed' AND e.provider = 'comicvine' AND cv.cover_image_url IS NOT NULL
ORDER BY i.id, (m.status = 'confirmed') DESC, m.confidence DESC NULLS LAST, m.updated_at DESC, m.id DESC
"#;

/// Coverage totals plus the qualifying-pool count in one row. Mirrors the
/// library loader's `coverage` semantics exactly (rated/read/unread buckets
/// over identity-deduped canonical issues, metadata when any credit exists).
pub(super) const COVERAGE_TOTAL_SQL: &str = r#"
WITH g AS (
  SELECT DISTINCT issue_id, status, rating FROM showcase_pairs
),
m AS (
  SELECT issue_id, count(*) FILTER (WHERE creator_id IS NOT NULL) AS credits
  FROM showcase_pairs GROUP BY issue_id
)
SELECT
  count(*) FILTER (WHERE g.rating IS NOT NULL) AS rated_total,
  count(*) FILTER (WHERE g.rating IS NOT NULL AND m.credits > 0) AS rated_with,
  count(*) FILTER (WHERE g.status = 'read' AND g.rating IS NULL) AS read_unrated_total,
  count(*) FILTER (WHERE g.status = 'read' AND g.rating IS NULL AND m.credits > 0) AS read_unrated_with,
  count(*) FILTER (WHERE g.status = 'unread') AS unread_total,
  count(*) FILTER (WHERE g.status = 'unread' AND m.credits > 0) AS unread_with,
  (SELECT count(*) FROM (
     SELECT creator_id FROM showcase_pairs
     WHERE roles && ARRAY['writer','artist','penciler','inker','colorist','letterer','cover']
       AND rating IS NOT NULL
     GROUP BY creator_id HAVING count(*) >= 6) s) AS total_qualifying
FROM g JOIN m ON m.issue_id = g.issue_id
"#;

/// The seeded traversal (#6867): qualifying creators with at least
/// `MIN_EXHIBITION_RATED_ISSUES` exhibiting, rated, identity-deduped issues,
/// floor-checked on six distinct usable display covers, ordered by
/// `substr(sha256('seed:creator:N'), 1, 8), creator key` — byte-identical to
/// the Rust `shuffle_key` order. `$1` is the seed as text, `$2` the page
/// offset. Returns total qualifying pools on every row.
pub(super) const WINNERS_SQL: &str = r#"
WITH per_creator AS (
  SELECT creator_id, count(*) AS ratings_count, sum(rating) AS rating_sum
  FROM showcase_pairs
  WHERE roles && ARRAY['writer','artist','penciler','inker','colorist','letterer','cover']
    AND rating IS NOT NULL
  GROUP BY creator_id HAVING count(*) >= 6
),
distinct_covers AS (
  SELECT p.creator_id, count(DISTINCT showcase_display_cover_url(btrim(c.cover_url))) AS dc
  FROM showcase_pairs p
  JOIN showcase_covers c ON c.issue_id = p.issue_id
  WHERE p.roles && ARRAY['writer','artist','penciler','inker','colorist','letterer','cover']
    AND p.rating IS NOT NULL AND btrim(c.cover_url) <> ''
  GROUP BY p.creator_id
),
floor_map AS (
  SELECT p.*, coalesce(dc.dc, 0) AS distinct_covers
  FROM per_creator p LEFT JOIN distinct_covers dc USING (creator_id)
),
ranked AS (
  SELECT f.*, row_number() OVER (
           ORDER BY substring(showcase_sha256($1 || ':creator:' || f.creator_id::text) from 1 for 8),
                    'creator:' || f.creator_id
         ) AS rn,
         count(*) OVER () AS total_qualifying
  FROM floor_map f
)
SELECT rn, total_qualifying, creator_id, ratings_count, rating_sum::float8
FROM ranked
WHERE rn > $2 AND distinct_covers >= 6
ORDER BY rn
LIMIT 2
"#;

/// Exhibition statistics for the winning creators (<= 2 rows): rating sum and
/// count feed the Rust `round2(mean(..))`; the role union is the qualifying
/// population's stable-ordered deduplicated list over ALL roles on the
/// qualifying credits (including non-exhibiting ones), matching the library
/// loader; the display name comes from the creator's earliest pair row, the
/// library loader's first-seen order.
pub(super) const WINNER_STATS_SQL: &str = r#"
WITH qualifying_rows AS (
  SELECT p.creator_id, r AS role
  FROM showcase_pairs p
  CROSS JOIN LATERAL unnest(p.roles) AS r
  WHERE p.creator_id = ANY($1::bigint[])
    AND p.roles && ARRAY['writer','artist','penciler','inker','colorist','letterer','cover']
    AND p.rating IS NOT NULL
),
roles AS (
  SELECT creator_id, array_agg(DISTINCT role ORDER BY role) AS credited_roles
  FROM qualifying_rows GROUP BY creator_id
),
display_name AS (
  SELECT DISTINCT ON (creator_id) creator_id, display_name
  FROM showcase_pairs
  WHERE creator_id = ANY($1::bigint[])
  ORDER BY creator_id, issue_id, roles
)
SELECT r.creator_id, r.credited_roles, d.display_name
FROM roles r JOIN display_name d USING (creator_id)
"#;

/// Scene issues for up to two winning creators (<= 128 rows): qualifying
/// issues ordered by rating desc, then the seeded issue tie-break, then
/// issue id; issues without a usable stored cover are skipped, provider size
/// aliases count once against the display URL (#7223), the wire keeps the
/// trimmed stored URL. `$1` is the winning creator ids, `$2` the seed.
pub(super) const SCENES_SQL: &str = r#"
WITH scene_rows AS (
  SELECT p.creator_id, p.issue_id, p.issue_number, p.thread_id, p.thread_title, p.rating,
         btrim(c.cover_url) AS cover_url,
         showcase_display_cover_url(btrim(c.cover_url)) AS display_url,
         substring(showcase_sha256($2 || ':issue:' || p.issue_id::text) from 1 for 8) AS tie_bytes
  FROM showcase_pairs p
  JOIN showcase_covers c ON c.issue_id = p.issue_id
  WHERE p.creator_id = ANY($1::bigint[])
    AND p.roles && ARRAY['writer','artist','penciler','inker','colorist','letterer','cover']
    AND p.rating IS NOT NULL AND btrim(c.cover_url) <> ''
),
kept AS (
  SELECT DISTINCT ON (creator_id, display_url)
         creator_id, issue_id, issue_number, thread_id, thread_title, rating,
         cover_url, display_url, tie_bytes
  FROM scene_rows
  ORDER BY creator_id, display_url, rating DESC, tie_bytes, issue_id
),
ranked AS (
  SELECT *, row_number() OVER (PARTITION BY creator_id ORDER BY rating DESC, tie_bytes, issue_id) AS scene_rn
  FROM kept
)
SELECT creator_id, issue_id, issue_number, thread_id, thread_title, rating, cover_url
FROM ranked
WHERE scene_rn <= 64
ORDER BY creator_id, scene_rn
"#;

/// Fallback candidates: attributed canonical issues (any credit, any role)
/// excluding the issues the ranked scenes show, in id order, capped by the
/// caller at MAX_DISTINCT_ISSUES. `$1` is the scene issue ids.
pub(super) const FALLBACK_CANDIDATES_SQL: &str = r#"
SELECT DISTINCT issue_id, thread_id, thread_title, issue_number, rating
FROM showcase_pairs
WHERE creator_id IS NOT NULL AND issue_id <> ALL($1::bigint[])
ORDER BY issue_id
LIMIT $2
"#;
