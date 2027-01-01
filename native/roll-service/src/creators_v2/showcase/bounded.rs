#!/usr/bin/env -S bash -c 'cat > /home/runner/work/comic-pile/comic-pile/native/roll-service/src/creators_v2/showcase/bounded.rs << 'EOF'
#!/usr/bin/env -S bash -c 'cat > /home/runner/work/comic-pile/comic-pile/native/roll-service/src/creators_v2/showcase/bounded.rs << 'EOF'
! Set-based bounded reads for the creator showcase (#8355).
# The exhibition used to load the reader's whole library (every issue,
# credit and rating) and rank it in Rust. These statements mirror the
# canonical library semantics in SQL - identity-group canonical election
# (#6241), effective-rating folding onto the canonical copy, typed
# ComicVine person credits with manual thread credits as the per-issue
# fallback, and the exhibiting-role qualifying population (#7223) - the
# same chain the creator list statement in `list_page.rs` uses. Only
# bounded rows cross the wire back: eligible creator ids, per-batch
# statistics, deduped/capped scene candidates and a 128-row fallback
# candidate window. Cover distinctness is judged in SQL on the same
# normalized display URL `covers::display_cover_url` computes in Rust;
# `scene_issues` re-checks it before anything reaches the wire.
!
use crate::{db::query_error, issue_cover, ApiError};
use std::collections::HashMap;
!
! /// Full-population statistics for one eligible creator (#7223).
! pub(super) struct CreatorStats {
!     pub(super) display_name: String,
!     pub(super) ratings_count: i64,
!     pub(super) rating_sum: f64,
!     pub(super) credited_roles: Vec<String>,
! }
! 
! /// One scene candidate row, already cover-deduped and capped in SQL.
! pub(super) struct SceneCandidate {
!     pub(super) creator_id: i64,
!     pub(super) issue_id: i64,
!     pub(super) rating: f64,
!     pub(super) issue_number: String,
!     pub(super) thread_id: i64,
!     pub(super) thread_title: String,
!     pub(super) cover_url: String,
! }
! 
! /// One fallback candidate row from the bounded attributed window.
! pub(super) struct FallbackCandidate {
!     pub(super) issue_id: i64,
!     pub(super) issue_number: String,
!     pub(super) thread_id: i64,
!     pub(super) thread_title: String,
!     pub(super) rating: Option<f64>,
!     pub(super) cover_url: Option<String>,
! }
! 
! /// The exhibition floor (#7223), shared with the handler's pool filter.
! pub(super) const MIN_RATED: i64 = super::MIN_EXHIBITION_RATED_ISSUES as i64;
! 
! /// Rust `split_whitespace`'s Unicode White_Space characters, kept explicit
! /// because manual creator ids hash the normalized spelling (list_page).
! fn whitespace_expr() -> String {
!     [
!         9, 10, 11, 12, 13, 32, 133, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199,
!         8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288,
!     ]
!     .iter()
!     .map(|code| format!("chr({code})"))
!     .collect::<Vec<_>>()
!     .join(" || ")
! }
! 
! fn normalized(field: &str, whitespace: &str) -> String {
!     format!(
!         "btrim(regexp_replace(translate({field}, {whitespace}, repeat(' ', 25)), ' +', ' ', 'g'))"
!     )
! }
! 
! /// SQL form of `covers::display_cover_url` for one cover column: Comic Vine
! /// gamespot uploads serve one asset under `original`, `scale_large`,
! /// `scale_medium` and `scale_small`; the first resizable segment after the
! /// first `uploads` segment displays as `scale_small`. Scheme and host match
! /// case-insensitively (a ported host is not the canonical host); every other
! /// value keeps its exact stored form.
! fn display_cover_sql(column: &str) -> String {
!     format!(
!         r#"CASE WHEN {column} ~* '^https?://comicvine[.]gamespot[.]com/'
!             THEN COALESCE((
!                 SELECT parsed.origin || rebuilt.value || parsed.tail
!                 FROM (
!                     SELECT parts[1] AS origin, parts[2] AS path, parts[3] AS tail
!                     FROM (
!                         SELECT regexp_match(
!                             {column},
!                             '^(https?://comicvine[.]gamespot[.]com)(/[^?#]*)(.*)$',
!                             'i'
!                         ) AS parts
!                     ) matched
!                 ) parsed
!                 CROSS JOIN LATERAL (
!                     SELECT string_to_array(parsed.path, '/') AS segments
!                 ) split
!                 CROSS JOIN LATERAL (
!                     SELECT array_position(split.segments, 'uploads') AS uploads_at
!                 ) uploads
!                 CROSS JOIN LATERAL (
!                     SELECT min(numbered.ord) AS variant_at
!                     FROM unnest(split.segments) WITH ORDINALITY AS numbered(segment, ord)
!                     WHERE uploads.uploads_at IS NOT NULL
!                       AND numbered.ord > uploads.uploads_at
!                       AND numbered.segment IN (
!                           'original', 'scale_large', 'scale_medium', 'scale_small'
!                       )
!                 ) variant
!                 CROSS JOIN LATERAL (
!                     SELECT string_agg(
!                         CASE WHEN numbered.ord = variant.variant_at
!                              THEN 'scale_small' ELSE numbered.segment END,
!                         '/' ORDER BY numbered.ord
!                     ) AS value
!                     FROM unnest(split.segments) WITH ORDINALITY AS numbered(segment, ord)
!                 ) rebuilt
!                 WHERE uploads.uploads_at IS NOT NULL
!                   AND variant.variant_at IS NOT NULL
!             ), {column})
!             ELSE {column} END"#
!     )
! }
! 
! /// The elected-mapping cover lateral used by the old `load_covers`: the
! /// typed column filled at import (#7875), never the archive JSON.
! fn cover_lateral(issue_expr: &str) -> String {
!     let cover = issue_cover::typed_cover_sql("cv.cover_image_url");
!     format!(
!         "LEFT JOIN LATERAL (SELECT {cover} AS cover_url \
!          FROM issue_external_identity_mappings m \
!          JOIN external_identities x ON x.id = m.external_identity_id \
!          LEFT JOIN comicvine_issues cv ON cv.external_identity_id = x.id \
!          WHERE m.issue_id = {issue_expr} AND x.entity_type = 'issue' AND m.status = 'confirmed' AND x.provider = 'comicvine' \
!            AND m.confidence DESC NULLS LAST, \
!                   m.updated_at DESC, m.id DESC LIMIT 1) mapping ON true"
!     )
! }
! 
! /// The shared canonical-library chain ending at per-role `credit_rows`
! /// (one row per group/creator/role) and folded `group_rating`. `$1` is the
! /// reader id on every statement built here.
! fn chain_sql() -> String {
!     let whitespace = whitespace_expr();
!     let manual_name = normalized("mc.name", &whitespace);
!     let manual_role = normalized("mc.role", &whitespace);
!     let cv_role = normalized("ce.role", &whitespace);
!     format!(
!         "WITH live AS (\
!              SELECT i.id::bigint AS id, i.thread_id::bigint AS thread_id, \
!                     i.catalog_issue_id::bigint AS catalog_issue_id, i.status, \
!                     i.issue_number, t.title AS thread_title \
!              FROM issues i JOIN threads t ON t.id = i.thread_id \
!              WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL), \
!          identity_evidence AS (\
!              SELECT m.issue_id::bigint AS issue_id, \
!                     m.external_identity_id::bigint AS identity_id \
!              FROM issue_external_identity_mappings m \
!              JOIN external_identities e ON e.id = m.external_identity_id \
!              JOIN live l ON l.id = m.issue_id \
!              WHERE m.status = 'confirmed' AND e.provider = 'comicvine' \
!                    AND e.entity_type = 'issue' \
!              UNION ALL \
!              SELECT l.id, ci.canonical_external_identity_id::bigint \
!              FROM live l \
!              JOIN catalog_issues ci ON ci.id = l.catalog_issue_id \
!              JOIN external_identities e ON e.id = ci.canonical_external_identity_id \
!              WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'), \
!          identity AS (\
!              SELECT issue_id, MIN(identity_id) AS identity_id \
!              FROM identity_evidence GROUP BY issue_id), \
!          groups AS (\
!              SELECT l.id, l.thread_id, l.status, \
!                     COALESCE(i.identity_id, -l.id) AS grp \
!              FROM live l LEFT JOIN identity i ON i.issue_id = l.id), \
!          canonical AS (\
!              SELECT grp, MIN(id) AS canonical_id FROM groups GROUP BY grp), \
!          issue_rating AS (\
!              SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint AS issue_id, \
!                     ev.rating::float8 AS rating \
!              FROM events ev JOIN groups g ON g.id = ev.issue_id \
!              WHERE ev.user_id = $1 AND ev.type = 'rate' AND ev.issue_id IS NOT NULL \
!                    AND ev.rating IS NOT NULL AND ev.undone_by_snapshot_id IS NULL \
!              ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC), \
!          group_rating AS (\
!              SELECT grp, rating FROM (\
!                  SELECT g.grp, ir.rating, \
!                         ROW_NUMBER() OVER (\
!                             PARTITION BY g.grp \
!                             ORDER BY (g.id = c.canonical_id) DESC, g.id ASC) AS rn \
!                  FROM groups g \
!                  JOIN canonical c ON c.grp = g.grp \
!                  JOIN issue_rating ir ON ir.issue_id = g.id) ranked \
!              WHERE rn = 1), \
!          issue_cv AS (\
!              SELECT DISTINCT g.id \
!              FROM groups g \
!              JOIN issue_external_identity_mappings m \
!                ON m.issue_id = g.id::integer AND m.status = 'confirmed' \
!              JOIN external_identities e \
!                ON e.id = m.external_identity_id AND e.provider = 'comicvine' \
!              JOIN comicvine_issue_entities ce \
!                ON ce.issue_external_identity_id = m.external_identity_id \
!               AND ce.kind = 'person' \
!              JOIN comicvine_entities entity \
!                ON entity.kind = ce.kind AND entity.comicvine_id = ce.comicvine_id), \
!          manual_rows AS (\
!              SELECT DISTINCT mc.thread_id, {manual_name} AS name, \
!                     CASE lower({manual_role}) \
!                          WHEN 'cover artist' THEN 'cover' \
!                          WHEN 'penciller' THEN 'penciler' \
!                          ELSE nullif(lower({manual_role}), '') END AS role \
!              FROM thread_manual_credits mc \
!              WHERE mc.thread_id IN (SELECT thread_id::integer FROM live) \
!                    AND {manual_name} <> ''), \
!          manual_hashes AS MATERIALIZED (\
!              SELECT DISTINCT name, sha256(convert_to(name, 'UTF8')) AS digest \
!              FROM manual_rows), \
!          manual_ids AS (\
!              SELECT h.name, (1000000000 + mod(sum(get_byte(h.digest, n)::numeric * \
!                           power(256::numeric, 31 - n)), 1000000000))::bigint AS creator_id \
!              FROM manual_hashes h CROSS JOIN generate_series(0, 31) n GROUP BY h.name), \
!          manual AS (\
!              SELECT m.thread_id, k.creator_id, m.name, m.role \
!              FROM manual_rows m JOIN manual_ids k USING (name)), \
!          credit_rows AS (\
!              SELECT g.grp, ce.comicvine_id::bigint AS creator_id, \
!                     entity.name AS name, \
!                     CASE lower({cv_role}) \
!                      WHEN 'cover artist' THEN 'cover' \
!                      WHEN 'penciller' THEN 'penciler' \
!                      ELSE nullif(lower({cv_role}), '') END AS role \
!              FROM groups g \
!              JOIN issue_external_identity_mappings m \
!                ON m.issue_id = g.id::integer AND m.status = 'confirmed' \
!              JOIN external_identities e \
!                ON e.id = m.external_identity_id AND e.provider = 'comicvine' \
!              JOIN comicvine_issue_entities ce \
!                ON ce.issue_external_identity_id = m.external_identity_id \
!               AND ce.kind = 'person' \
!              JOIN comicvine_entities entity \
!                ON entity.kind = ce.kind AND entity.comicvine_id = ce.comicvine_id \
!              UNION ALL \
!              SELECT g.grp, m2.creator_id, m2.name, m2.role \
!              FROM groups g \
!              JOIN manual m2 ON m2.thread_id = g.thread_id \
!              WHERE NOT EXISTS (SELECT 1 FROM issue_cv ic WHERE ic.id = g.id)) "
!         )
!     )
! }
! 
! /// Qualifying population (#7223): distinct canonical rated groups per
! /// creator carrying at least one exhibiting credit, plus full-population
! /// statistics (count/sum over every qualifying group, the deduplicated
! /// union of all of the creator's roles on those groups, and the display
! /// name from the creator's earliest canonical credited issue).
! fn qualifying_sql() -> String {
!     let exhibiting = super::super::HEADLINE_ROLES
!         .iter()
!         .chain(std::iter::once(&"cover"))
!         .map(|role| format!("'{role}'"))
!         .collect::<Vec<_>>()
!         .join(", ");
!     format!(
!         ", qualifying_pairs AS (\
!              SELECT DISTINCT cr.grp, cr.creator_id \
#              FROM credit_rows cr \
!              JOIN group_rating gr ON gr.grp = cr.grp \
#              WHERE cr.role = ANY(ARRAY[{exhibiting}])), \
#          creator_stats AS (\
#              SELECT p.creator_id, count(*)::bigint AS ratings_count, \
#                     sum(gr.rating)::float8 AS rating_sum \
#              FROM qualifying_pairs p \
#              JOIN group_rating gr ON gr.grp = p.grp \
#              GROUP BY p.creator_id), \
#          creator_names AS (\
#              SELECT p.creator_id, \
#                     (array_agg(cr.name ORDER BY c.canonical_id, cr.name))[1] AS display_name, \
#                     coalesce(array_agg(DISTINCT cr.role) \
#                              FILTER (WHERE cr.role IS NOT NULL), \
#                              ARRAY[]::text[]) AS credited_roles \
#              FROM qualifying_pairs p \
#              JOIN credit_rows cr ON cr.grp = p.grp AND cr.creator_id = p.creator_id \
#              JOIN canonical c ON c.grp = p.grp \
#              GROUP BY p.creator_id) "
#         )
!     )
! }
! 
! /// Eligible creator ids only (the >=6 rated exhibiting floor). The handler
! /// shuffles this compact list with the existing seeded key and slices the
! /// requested page in Rust, so no other library row crosses the wire.
! pub(super) fn eligible_ids_sql() -> String {
!     format!(
!         "{}SELECT creator_id FROM creator_stats WHERE ratings_count >= {MIN_RATED}",
#         qualifying_sql_prefix()
!     )
! }
! 
! fn qualifying_sql_prefix() -> String {
!     format!("{}{}", chain_sql(), qualifying_sql())
! }
! 
! /// Statistics for one batch of candidate creators.
! pub(super) fn creator_stats_sql() -> String {
#         format!(
#             "{}SELECT s.creator_id, n.display_name, s.ratings_count, s.rating_sum, \
#                 n.credited_roles \
#              FROM creator_stats s \
#              JOIN creator_names n ON n.creator_id = s.creator_id \
#              WHERE s.creator_id = ANY($2::bigint[]) AND s.ratings_count >= {MIN_RATED} \
#              ORDER BY s.creator_id",
#             qualifying_sql_prefix()
#         )
#     }
! }
! 
! /// Scene candidates for one batch: qualifying rated canonical issues with
! /// a usable cover, deduped by normalized display URL within the creator
! /// and capped per creator, in rating-desc / seeded-tie / issue-id order.
! /// `$2` is the creator batch, `$3` the exhibition seed (the same sha256
! /// tie key `order::issue_tie_key` computes in Rust, first eight bytes).
! pub(super) fn scene_sql() -> String {
#         let display = display_cover_sql("cover_url");
#         let lateral = cover_lateral("l.id");
#         format!(
#             "{}, scene_raw AS (\
#                  SELECT p.creator_id AS creator_id, c.canonical_id AS issue_id, \
#                     gr.rating AS rating, l.issue_number AS issue_number, \
#                     l.thread_id AS thread_id, l.thread_title AS thread_title, \
#                     btrim(mapping.cover_url, E' \\t\\n\\r\\f' || chr(11)) AS cover_url, \
#                     substring(sha256(convert_to(($3::bigint)::text || ':issue:' || \
#                                c.canonical_id::text, 'UTF8')) FROM 1 FOR 8) AS tie_key \
#             FROM qualifying_pairs p \
#             JOIN group_rating gr ON gr.grp = p.grp \
#             JOIN canonical c ON c.grp = p.grp \
#             JOIN live l ON l.id = c.canonical_id \
#             {lateral} \
#             WHERE p.creator_id = ANY($2::bigint[])), \
#             usable AS (\
#                  SELECT *, {display} AS display_url \
#                  FROM scene_raw WHERE cover_url <> ''), \
#             deduped AS (\
#                  SELECT *, ROW_NUMBER() OVER (\
#                          PARTITION BY creator_id, display_url \
#                          ORDER BY rating DESC, tie_key, issue_id) AS rn1 \
#             FROM usable), \
#             ranked AS (\
#                  SELECT *, ROW_NUMBER() OVER (\
#                          PARTITION BY creator_id \
#                          ORDER BY rating DESC, tie_key, issue_id) AS rn2 \
#             FROM deduped WHERE rn1 = 1) \
#             SELECT creator_id, issue_id, rating, issue_number, thread_id, \
#                    thread_title, cover_url \
#             FROM ranked WHERE rn2 <= {} \
#             ORDER BY creator_id, rating DESC, tie_key, issue_id",
#             qualifying_sql_prefix(),
#             super::MAX_ISSUES_PER_SCENE
#         )
#     }
! }
! 
! /// Fallback candidates: attributed canonical issues in id order, excluding
! /// issues a ranked scene already shows, windowed to the same bounded
! /// candidate count the in-Rust selection always considered. `$2` is the
! /// ranked scenes' issue ids.
! pub(super) fn fallback_sql() -> String {
#         let lateral = cover_lateral("l.id");
#         format!(
#             "{}SELECT c.canonical_id AS issue_id, l.issue_number, l.thread_id, \
#                  l.thread_title, gr.rating, mapping.cover_url \
#           FROM canonical c \
#           JOIN live l ON l.id = c.canonical_id \
#           JOIN (SELECT DISTINCT grp FROM credit_rows) attributed \
#              ON attributed.grp = c.grp \
#           LEFT JOIN group_rating gr ON gr.grp = c.grp \
#           {lateral} \
#           WHERE c.canonical_id <> ALL($2::bigint[]) \
#           ORDER BY c.canonical_id \
#           LIMIT {}",
#             chain_sql(),
#             super::MAX_DISTINCT_ISSUES
#         )
#     }
! }
! 
! pub(super) async fn eligible_creator_ids<C>(
#             connection: &C,
#             user_id: i32,
#             ) -> Result<Vec<i64>, ApiError>
!             where
#             C: tokio_postgres::GenericClient + Sync,
#             {
#             let rows = connection
#                 .query(eligible_ids_sql().as_str(), &[&user_id])
#                 .await
#                 .map_err(query_error)?;
#             Ok(rows.iter().map(|row| row.get::<_, i64>(0)).collect())
#         }
! 
! pub(super) async fn creator_stats<C>(
#             connection: &C,
#             user_id: i32,
#             batch: &[i64],
#             ) -> Result<HashMap<i64, CreatorStats>, ApiError>
#             where
#             C: tokio_postgres::GenericClient + Sync,
#             {
#             let rows = connection
#                 .query(creator_stats_sql().as_str(), &[&user_id, &batch])
#                 .await
#                 .map_err(query_error)?;
#             let mut stats = HashMap::new();
#             for row in rows {
#                 let creator_id: i64 = row.get(0);
#                 stats.insert(
#                     creator_id,
#                     CreatorStats {
#                         display_name: row.get(1),
#                         ratings_count: row.get(2),
#                         rating_sum: row.get(3),
#                         credited_roles: row.get(4),
#                     },
#                 );
#             }
#             Ok(stats)
#         }
! 
! pub(super) async fn scene_candidates<C>(
#             connection: &C,
#             user_id: i32,
#             batch: &[i64],
#             seed: u32,
#             ) -> Result<Vec<SceneCandidate>, ApiError>
#             where
#             C: tokio_postgres::GenericClient + Sync,
#             {
#             let seed = i64::from(seed);
#             let rows = connection
#                 .query(scene_sql().as_str(), &[&user_id, &batch, &seed])
#                 .await
#                 .map_err(query_error)?;
#             Ok(rows
#                 .iter()
#                 .map(|row| SceneCandidate {
#                     creator_id: row.get(0),
#                     issue_id: row.get(1),
#                     rating: row.get(2),
#                     issue_number: row.get(3),
#                     thread_id: row.get(4),
#                     thread_title: row.get(5),
#                     cover_url: row.get(6),
#                 })
#                 .collect())
#         }
! 
! pub(super) async fn fallback_candidates<C>(
#             connection: &C,
#             user_id: i32,
#             scene_issue_ids: &[i64],
#             ) -> Result<Vec<FallbackCandidate>, ApiError>
#             where
#             C: tokio_postgres::GenericClient + Sync,
#             {
#             let rows = connection
#                 .query(fallback_sql().as_str(), &[&user_id, &scene_issue_ids])
#                 .await
#                 .map_err(query_error)?;
#             Ok(rows
#                 .iter()
#                 .map(|row| FallbackCandidate {
#                     issue_id: row.get(0),
#                     issue_number: row.get(1),
#                     thread_id: row.get(2),
#                     thread_title: row.get(3),
#                     rating: row.try_get(4).ok().flatten(),
#                     cover_url: row.try_get(5).ok().flatten(),
#                 })
#                 .collect())
#         }
! }
EOF