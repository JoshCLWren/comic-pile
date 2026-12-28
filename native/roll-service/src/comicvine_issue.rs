//! Owner-scoped exact-issue ComicVine metadata and optional related discovery.
use crate::{auth::VerifiedAccessClaims, db, ApiError, AppState};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

macro_rules! metadata_ctes {
    () => { r#"
WITH auth AS (
  SELECT u.id AS user_id,
         COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0) AS password_epoch,
         EXISTS(SELECT 1 FROM revoked_tokens r WHERE r.jti=$2) AS revoked
  FROM users u WHERE u.username=$1 LIMIT 1
), me AS (
  SELECT user_id FROM auth WHERE NOT revoked AND password_epoch <= $3
), owned AS (
  SELECT i.id, i.thread_id FROM issues i JOIN threads t ON t.id=i.thread_id
  JOIN me ON me.user_id=t.user_id WHERE i.id=$4 LIMIT 1
), mapped AS MATERIALIZED (
  SELECT ei.id, ei.external_id, ei.external_url,
         ei.provider_updated_at, ei.updated_at,
         -- metadata-json-archive-read: raw-payload freshness checks (deep fetch completeness, date_last_updated, deep_metadata_refreshed_at)
         ei.metadata_json::jsonb AS archive_metadata,
         ci.volume_comicvine_id, ci.issue_number, ci.name,
         ci.cover_date::text AS cover_date, ci.store_date::text AS store_date,
         ci.cover_image_url, ci.site_url, ci.description,
         ci.volume_name, ci.publisher_name AS issue_publisher_name,
         -- Canonical publisher comes from the owned thread's confirmed series
         -- identity, but only when that series is the exact issue's provider
         -- volume: a corrected issue from another run keeps its own series
         -- name and must not inherit an unrelated thread publisher. The issue
         -- publisher fallback is a sibling of that lookup, not nested inside
         -- it, so an issue-only mapping still resolves a publisher.
         COALESCE(
           (
             SELECT NULLIF(cv.publisher_name, '')
             FROM thread_external_series_mappings sm
             JOIN external_identities series ON series.id=sm.external_identity_id
             JOIN comicvine_volumes cv ON cv.external_identity_id = series.id
             WHERE sm.thread_id=(SELECT thread_id FROM owned)
               AND sm.status='confirmed'
               AND series.provider='comicvine' AND series.entity_type='series'
               AND cv.comicvine_id = ci.volume_comicvine_id
             ORDER BY sm.confidence DESC NULLS LAST, series.id
             LIMIT 1
           ),
           NULLIF(ci.publisher_name, '')
         ) AS publisher,
         (SELECT jsonb_build_object('metron_issue_id', f.metron_issue_key, 'price', f.price::text, 'page_count', f.page_count, 'barcode', COALESCE(NULLIF(btrim(f.upc), ''), NULLIF(btrim(f.sku), '')), 'variants', COALESCE((SELECT array_agg(variant_metron_issue_id ORDER BY variant_metron_issue_id) FROM (SELECT variant_metron_issue_id FROM metron_issue_variants WHERE external_identity_id = f.external_identity_id ORDER BY variant_metron_issue_id LIMIT $5) v), ARRAY[]::bigint[]), 'reprints', COALESCE((SELECT array_agg(reprint_metron_issue_id ORDER BY reprint_metron_issue_id) FROM (SELECT reprint_metron_issue_id FROM metron_issue_reprints WHERE external_identity_id = f.external_identity_id ORDER BY reprint_metron_issue_id LIMIT $5) r), ARRAY[]::bigint[])) FROM metron_issue_facts f WHERE f.external_identity_id = ei.id LIMIT 1) AS metron -- #7808
  FROM issue_external_identity_mappings iem
  JOIN external_identities ei ON ei.id=iem.external_identity_id
  JOIN comicvine_issues ci ON ci.external_identity_id = ei.id
  JOIN owned ON owned.id=iem.issue_id
  WHERE iem.status='confirmed' AND ei.provider='comicvine' AND ei.entity_type='issue'
  ORDER BY iem.confidence DESC NULLS LAST, ei.id LIMIT 1
), has_person_credits AS (
  SELECT m.id, EXISTS (
    SELECT 1 FROM comicvine_issue_entities cie
    WHERE cie.issue_external_identity_id = m.id AND cie.kind = 'person'
  ) AS has_credits
  FROM mapped m
), freshness AS (
  SELECT m.*,
    CASE
      -- metadata-json-archive-read: raw-payload completeness check (deep fetch required keys)
      WHEN NOT COALESCE(
          (m.archive_metadata->'raw_provider_payload') ?& ARRAY[
            'id', 'name', 'issue_number', 'cover_date', 'store_date', 'image',
            'volume', 'person_credits', 'character_credits', 'team_credits',
            'story_arc_credits', 'date_last_updated'
          ], false) THEN TRUE
      -- metadata-json-archive-read: provider revision newer than our deep fetch (date_last_updated / deep_metadata_refreshed_at)
      WHEN m.archive_metadata->>'deep_metadata_refreshed_at' IS NOT NULL
        AND m.archive_metadata->'raw_provider_payload'->>'date_last_updated' IS NOT NULL
        AND LEFT(replace(
          m.archive_metadata->'raw_provider_payload'->>'date_last_updated', ' ', 'T'), 19) >
          LEFT(m.archive_metadata->>'deep_metadata_refreshed_at', 19)
      THEN TRUE
      -- A deep response with empty creator_credits / person_credits is a
      -- genuine fetch but is not permanently healthy: recheck after 7 days,
      -- materially sooner than the 30-day window for complete rows, so a
      -- late-arriving or repaired provider roster is picked up without a
      -- hot loop. Mirrors comicvine_provider::needs_provider_fetch exactly.
      WHEN m.provider_updated_at IS NOT NULL THEN
        -- metadata-json-archive-read: provider revision freshness (date_last_updated)
        (m.archive_metadata->'raw_provider_payload'->>'date_last_updated' IS NOT NULL
          AND LEFT(replace(
            m.archive_metadata->'raw_provider_payload'->>'date_last_updated', ' ', 'T'), 19) <
          to_char(m.provider_updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS'))
        OR (
          NOT COALESCE((SELECT has_credits FROM has_person_credits hpc WHERE hpc.id = m.id), false)
          -- metadata-json-archive-read: deep fetch freshness timestamp
          AND m.archive_metadata->>'deep_metadata_refreshed_at' IS NOT NULL
          AND LEFT(m.archive_metadata->>'deep_metadata_refreshed_at', 19) <= to_char((now() AT TIME ZONE 'UTC') - interval '7 days', 'YYYY-MM-DD"T"HH24:MI:SS')
        )
        OR (
          NOT COALESCE((SELECT has_credits FROM has_person_credits hpc WHERE hpc.id = m.id), false)
          -- metadata-json-archive-read: deep fetch freshness timestamp
          AND m.archive_metadata->>'deep_metadata_refreshed_at' IS NULL
        )
        OR (
          -- metadata-json-archive-read: deep fetch freshness timestamp
          m.archive_metadata->>'deep_metadata_refreshed_at' IS NOT NULL
          AND LEFT(m.archive_metadata->>'deep_metadata_refreshed_at', 19) <= to_char((now() AT TIME ZONE 'UTC') - interval '30 days', 'YYYY-MM-DD"T"HH24:MI:SS')
        )
      ELSE
        (
          NOT COALESCE((SELECT has_credits FROM has_person_credits hpc WHERE hpc.id = m.id), false)
          AND m.updated_at <= now()-interval '7 days'
        )
        OR (
          -- metadata-json-archive-read: deep fetch freshness timestamp
          m.archive_metadata->>'deep_metadata_refreshed_at' IS NOT NULL
          AND LEFT(m.archive_metadata->>'deep_metadata_refreshed_at', 19) <= to_char((now() AT TIME ZONE 'UTC') - interval '30 days', 'YYYY-MM-DD"T"HH24:MI:SS')
        )
        OR (
          NOT COALESCE((SELECT has_credits FROM has_person_credits hpc WHERE hpc.id = m.id), false)
          -- metadata-json-archive-read: deep fetch freshness timestamp
          AND m.archive_metadata->>'deep_metadata_refreshed_at' IS NULL
        )
    END AS needs_repair
  FROM mapped m
 )"# };
}

const CORE_READ_SQL: &str = concat!(
    metadata_ctes!(),
    r#"
, mapped_creators AS (
  SELECT COALESCE(jsonb_agg(jsonb_build_object(
    'creator_id', p.comicvine_id, 'name', p.name, 'roles', p.roles)
    ORDER BY p.ordinal), '[]'::jsonb) AS creators
  FROM (
    SELECT e.comicvine_id, e.name, MIN(ie.ordinal) AS ordinal,
           COALESCE(array_agg(ie.role ORDER BY ie.role) FILTER (WHERE ie.role IS NOT NULL), ARRAY[]::text[]) AS roles
    FROM comicvine_issue_entities ie
    JOIN comicvine_entities e ON e.kind=ie.kind AND e.comicvine_id=ie.comicvine_id
    WHERE ie.issue_external_identity_id = (SELECT id FROM freshness)
      AND ie.kind='person'
    GROUP BY e.comicvine_id, e.name
  ) p
)
SELECT jsonb_build_object(
 'auth', (SELECT jsonb_build_object('password_epoch',password_epoch,'revoked',revoked) FROM auth),
 'owned', EXISTS(SELECT 1 FROM owned),
 'mapped', (SELECT jsonb_build_object(
   'external_id',external_id,'external_url',external_url,
   'site_url',site_url,'publisher',publisher,'metron',metron,'needs_repair',needs_repair,
   'series_id',volume_comicvine_id,'series_name',volume_name,
   'issue_number',issue_number,'name',name,'description',description,
   'image_url',cover_image_url,'cover_date',cover_date,'store_date',store_date,
   'creators',(SELECT creators FROM mapped_creators),
   'metadata_status', CASE
     WHEN needs_repair THEN 'needs_hydration'
     -- metadata-json-archive-read: raw-payload completeness check for status label
     WHEN NOT COALESCE((archive_metadata->'raw_provider_payload') ?& ARRAY[
       'id','name','issue_number','cover_date','store_date','image','volume',
       'person_credits','character_credits','team_credits','story_arc_credits','date_last_updated'
     ], false) THEN 'not_deep_fetched'
     WHEN NOT COALESCE((SELECT has_credits FROM has_person_credits hpc WHERE hpc.id = freshness.id), false)
       THEN 'deep_fetched_no_credits'
     ELSE 'complete'
   END
 ) FROM freshness)
)::text
"#
);

const READ_SQL: &str = concat!(
    metadata_ctes!(),
    r#"
, mapped_creators AS (
  SELECT COALESCE(jsonb_agg(jsonb_build_object(
    'creator_id', p.comicvine_id, 'name', p.name, 'roles', p.roles)
    ORDER BY p.ordinal), '[]'::jsonb) AS creators
  FROM (
    SELECT e.comicvine_id, e.name, MIN(ie.ordinal) AS ordinal,
           COALESCE(array_agg(ie.role ORDER BY ie.role) FILTER (WHERE ie.role IS NOT NULL), ARRAY[]::text[]) AS roles
    FROM comicvine_issue_entities ie
    JOIN comicvine_entities e ON e.kind=ie.kind AND e.comicvine_id=ie.comicvine_id
    WHERE ie.issue_external_identity_id = (SELECT id FROM freshness)
      AND ie.kind='person'
    GROUP BY e.comicvine_id, e.name
  ) p
), arc_refs AS (
  SELECT ie.comicvine_id::int AS arc_id, ie.ordinal,
         jsonb_build_object('id', ie.comicvine_id, 'name', e.name, 'site_detail_url', e.site_url) AS reference
  FROM comicvine_issue_entities ie
  JOIN comicvine_entities e ON e.kind=ie.kind AND e.comicvine_id=ie.comicvine_id
  WHERE ie.issue_external_identity_id = (SELECT id FROM freshness)
    AND ie.kind='story_arc'
  GROUP BY ie.comicvine_id, ie.ordinal, e.name, e.site_url
  ORDER BY ie.ordinal, ie.comicvine_id
  LIMIT 10
), related AS (
  SELECT a.arc_id, e2.id AS identity_id, e2.external_id, e2.external_url,
         ci2.volume_name, ci2.issue_number, ci2.name, ci2.cover_date::text AS cover_date, ci2.site_url
  FROM arc_refs a
  CROSS JOIN mapped m
  JOIN LATERAL (
    SELECT ei.id, ei.external_id, ei.external_url
    FROM comicvine_issue_entities cie
    JOIN external_identities ei ON ei.id = cie.issue_external_identity_id
    WHERE cie.kind='story_arc' AND cie.comicvine_id = a.arc_id
      AND ei.provider='comicvine' AND ei.entity_type='issue'
      AND ei.external_id <> m.external_id
    GROUP BY ei.id, ei.external_id, ei.external_url
    ORDER BY ei.external_id, ei.id LIMIT 60
  ) e2 ON true
  JOIN comicvine_issues ci2 ON ci2.external_identity_id = e2.id
), related_projected AS (
  SELECT r.arc_id, r.external_id, r.external_url, r.volume_name, r.issue_number, r.name, r.cover_date, r.site_url,
    COALESCE((
      SELECT jsonb_agg(jsonb_build_object(
        'issue_id', i.id, 'thread_id', t.id, 'thread_title', t.title,
        'issue_number', i.issue_number, 'status', i.status)
        ORDER BY t.title, i.position, i.id)
      FROM issue_external_identity_mappings em
      JOIN issues i ON i.id=em.issue_id
      JOIN threads t ON t.id=i.thread_id
      JOIN me ON me.user_id=t.user_id
      WHERE em.external_identity_id=r.identity_id AND em.status='confirmed'
    ), '[]'::jsonb) AS comicpile_matches
  FROM related r
), arc_totals AS (
  SELECT a.arc_id,
    (SELECT count(DISTINCT ei.external_id)::int
     FROM comicvine_issue_entities cie
     JOIN external_identities ei ON ei.id = cie.issue_external_identity_id
     CROSS JOIN mapped m
     WHERE cie.kind='story_arc' AND cie.comicvine_id = a.arc_id
       AND ei.provider='comicvine' AND ei.entity_type='issue'
       AND ei.external_id <> m.external_id) AS total
  FROM arc_refs a
), character_refs AS (
  SELECT ie.comicvine_id::bigint AS entity_id, ie.ordinal,
         jsonb_build_object('id', ie.comicvine_id, 'name', e.name, 'site_detail_url', e.site_url) AS reference
  FROM comicvine_issue_entities ie
  JOIN comicvine_entities e ON e.kind=ie.kind AND e.comicvine_id=ie.comicvine_id
  WHERE ie.issue_external_identity_id = (SELECT id FROM freshness)
    AND ie.kind='character'
  GROUP BY ie.comicvine_id, ie.ordinal, e.name, e.site_url
  ORDER BY ie.ordinal, ie.comicvine_id
  LIMIT 10
), character_related AS (
  SELECT a.entity_id, e2.id AS identity_id, e2.external_id, e2.external_url,
         ci2.volume_name, ci2.issue_number, ci2.name, ci2.cover_date::text AS cover_date, ci2.site_url
  FROM character_refs a
  CROSS JOIN mapped m
  JOIN LATERAL (
    SELECT ei.id, ei.external_id, ei.external_url
    FROM comicvine_issue_entities cie
    JOIN external_identities ei ON ei.id = cie.issue_external_identity_id
    WHERE cie.kind='character' AND cie.comicvine_id = a.entity_id
      AND ei.provider='comicvine' AND ei.entity_type='issue'
      AND ei.external_id <> m.external_id
    GROUP BY ei.id, ei.external_id, ei.external_url
    ORDER BY ei.external_id, ei.id LIMIT 60
  ) e2 ON true
  JOIN comicvine_issues ci2 ON ci2.external_identity_id = e2.id
), character_related_projected AS (
  SELECT r.entity_id, r.external_id, r.external_url, r.volume_name, r.issue_number, r.name, r.cover_date, r.site_url,
    COALESCE((
      SELECT jsonb_agg(jsonb_build_object(
        'issue_id', i.id, 'thread_id', t.id, 'thread_title', t.title,
        'issue_number', i.issue_number, 'status', i.status)
        ORDER BY t.title, i.position, i.id)
      FROM issue_external_identity_mappings em
      JOIN issues i ON i.id=em.issue_id
      JOIN threads t ON t.id=i.thread_id
      JOIN me ON me.user_id=t.user_id
      WHERE em.external_identity_id=r.identity_id AND em.status='confirmed'
    ), '[]'::jsonb) AS comicpile_matches
  FROM character_related r
), character_totals AS (
  SELECT a.entity_id,
    (SELECT count(DISTINCT ei.external_id)::int
     FROM comicvine_issue_entities cie
     JOIN external_identities ei ON ei.id = cie.issue_external_identity_id
     CROSS JOIN mapped m
     WHERE cie.kind='character' AND cie.comicvine_id = a.entity_id
       AND ei.provider='comicvine' AND ei.entity_type='issue'
       AND ei.external_id <> m.external_id) AS total
  FROM character_refs a
), team_refs AS (
  SELECT ie.comicvine_id::bigint AS entity_id, ie.ordinal,
         jsonb_build_object('id', ie.comicvine_id, 'name', e.name, 'site_detail_url', e.site_url) AS reference
  FROM comicvine_issue_entities ie
  JOIN comicvine_entities e ON e.kind=ie.kind AND e.comicvine_id=ie.comicvine_id
  WHERE ie.issue_external_identity_id = (SELECT id FROM freshness)
    AND ie.kind='team'
  GROUP BY ie.comicvine_id, ie.ordinal, e.name, e.site_url
  ORDER BY ie.ordinal, ie.comicvine_id
  LIMIT 10
), team_related AS (
  SELECT a.entity_id, e2.id AS identity_id, e2.external_id, e2.external_url,
         ci2.volume_name, ci2.issue_number, ci2.name, ci2.cover_date::text AS cover_date, ci2.site_url
  FROM team_refs a
  CROSS JOIN mapped m
  JOIN LATERAL (
    SELECT ei.id, ei.external_id, ei.external_url
    FROM comicvine_issue_entities cie
    JOIN external_identities ei ON ei.id = cie.issue_external_identity_id
    WHERE cie.kind='team' AND cie.comicvine_id = a.entity_id
      AND ei.provider='comicvine' AND ei.entity_type='issue'
      AND ei.external_id <> m.external_id
    GROUP BY ei.id, ei.external_id, ei.external_url
    ORDER BY ei.external_id, ei.id LIMIT 60
  ) e2 ON true
  JOIN comicvine_issues ci2 ON ci2.external_identity_id = e2.id
), team_related_projected AS (
  SELECT r.entity_id, r.external_id, r.external_url, r.volume_name, r.issue_number, r.name, r.cover_date, r.site_url,
    COALESCE((
      SELECT jsonb_agg(jsonb_build_object(
        'issue_id', i.id, 'thread_id', t.id, 'thread_title', t.title,
        'issue_number', i.issue_number, 'status', i.status)
        ORDER BY t.title, i.position, i.id)
      FROM issue_external_identity_mappings em
      JOIN issues i ON i.id=em.issue_id
      JOIN threads t ON t.id=i.thread_id
      JOIN me ON me.user_id=t.user_id
      WHERE em.external_identity_id=r.identity_id AND em.status='confirmed'
    ), '[]'::jsonb) AS comicpile_matches
  FROM team_related r
), team_totals AS (
  SELECT a.entity_id,
    (SELECT count(DISTINCT ei.external_id)::int
     FROM comicvine_issue_entities cie
     JOIN external_identities ei ON ei.id = cie.issue_external_identity_id
     CROSS JOIN mapped m
     WHERE cie.kind='team' AND cie.comicvine_id = a.entity_id
       AND ei.provider='comicvine' AND ei.entity_type='issue'
       AND ei.external_id <> m.external_id) AS total
  FROM team_refs a
), creator_refs AS (
  SELECT ie.comicvine_id::bigint AS entity_id, ie.ordinal,
         jsonb_build_object('id', ie.comicvine_id, 'name', e.name, 'site_detail_url', e.site_url) AS reference
  FROM comicvine_issue_entities ie
  JOIN comicvine_entities e ON e.kind=ie.kind AND e.comicvine_id=ie.comicvine_id
  WHERE ie.issue_external_identity_id = (SELECT id FROM freshness)
    AND ie.kind='person'
  GROUP BY ie.comicvine_id, ie.ordinal, e.name, e.site_url
  ORDER BY ie.ordinal, ie.comicvine_id
  LIMIT 10
), creator_related AS (
  SELECT a.entity_id, e2.id AS identity_id, e2.external_id, e2.external_url,
         ci2.volume_name, ci2.issue_number, ci2.name, ci2.cover_date::text AS cover_date, ci2.site_url
  FROM creator_refs a
  CROSS JOIN mapped m
  JOIN LATERAL (
    SELECT ei.id, ei.external_id, ei.external_url
    FROM comicvine_issue_entities cie
    JOIN external_identities ei ON ei.id = cie.issue_external_identity_id
    WHERE cie.kind='person' AND cie.comicvine_id = a.entity_id
      AND ei.provider='comicvine' AND ei.entity_type='issue'
      AND ei.external_id <> m.external_id
    GROUP BY ei.id, ei.external_id, ei.external_url
    ORDER BY ei.external_id, ei.id LIMIT 60
  ) e2 ON true
  JOIN comicvine_issues ci2 ON ci2.external_identity_id = e2.id
), creator_related_projected AS (
  SELECT r.entity_id, r.external_id, r.external_url, r.volume_name, r.issue_number, r.name, r.cover_date, r.site_url,
    COALESCE((
      SELECT jsonb_agg(jsonb_build_object(
        'issue_id', i.id, 'thread_id', t.id, 'thread_title', t.title,
        'issue_number', i.issue_number, 'status', i.status)
        ORDER BY t.title, i.position, i.id)
      FROM issue_external_identity_mappings em
      JOIN issues i ON i.id=em.issue_id
      JOIN threads t ON t.id=i.thread_id
      JOIN me ON me.user_id=t.user_id
      WHERE em.external_identity_id=r.identity_id AND em.status='confirmed'
    ), '[]'::jsonb) AS comicpile_matches
  FROM creator_related r
), creator_totals AS (
  SELECT a.entity_id,
    (SELECT count(DISTINCT ei.external_id)::int
     FROM comicvine_issue_entities cie
     JOIN external_identities ei ON ei.id = cie.issue_external_identity_id
     CROSS JOIN mapped m
     WHERE cie.kind='person' AND cie.comicvine_id = a.entity_id
       AND ei.provider='comicvine' AND ei.entity_type='issue'
       AND ei.external_id <> m.external_id) AS total
  FROM creator_refs a
)
SELECT jsonb_build_object(
 'auth', (SELECT jsonb_build_object('password_epoch',password_epoch,'revoked',revoked) FROM auth),
 'owned', EXISTS(SELECT 1 FROM owned),
 'mapped', (SELECT jsonb_build_object(
   'external_id',external_id,'external_url',external_url,
   'site_url',site_url,'publisher',publisher,'metron',metron,'needs_repair',needs_repair,
   'series_id',volume_comicvine_id,'series_name',volume_name,
   'issue_number',issue_number,'name',name,'description',description,
   'image_url',cover_image_url,'cover_date',cover_date,'store_date',store_date,
   'creators',(SELECT creators FROM mapped_creators),
   'metadata_status', CASE
     WHEN needs_repair THEN 'needs_hydration'
     -- metadata-json-archive-read: raw-payload completeness check for status label
     WHEN NOT COALESCE((archive_metadata->'raw_provider_payload') ?& ARRAY[
       'id','name','issue_number','cover_date','store_date','image','volume',
       'person_credits','character_credits','team_credits','story_arc_credits','date_last_updated'
     ], false) THEN 'not_deep_fetched'
     WHEN NOT COALESCE((SELECT has_credits FROM has_person_credits hpc WHERE hpc.id = freshness.id), false)
       THEN 'deep_fetched_no_credits'
     ELSE 'complete'
   END
 ) FROM freshness),
 'arcs', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'id',arc_id,'reference',reference,'total',(SELECT total FROM arc_totals t WHERE t.arc_id=a.arc_id))
   ORDER BY ordinal) FROM arc_refs a),'[]'::jsonb),
 'related', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'arc_id',arc_id,'external_id',external_id,'external_url',external_url,
   'volume_name',volume_name,'issue_number',issue_number,'name',name,'cover_date',cover_date,'site_url',site_url,
   'comicpile_matches',comicpile_matches))
   FROM related_projected),'[]'::jsonb),
 'character_refs', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'id',entity_id,'reference',reference,'total',(SELECT total FROM character_totals t WHERE t.entity_id=a.entity_id))
   ORDER BY ordinal) FROM character_refs a),'[]'::jsonb),
 'character_related', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'entity_id',entity_id,'external_id',external_id,'external_url',external_url,
   'volume_name',volume_name,'issue_number',issue_number,'name',name,'cover_date',cover_date,'site_url',site_url,
   'comicpile_matches',comicpile_matches))
   FROM character_related_projected),'[]'::jsonb),
 'team_refs', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'id',entity_id,'reference',reference,'total',(SELECT total FROM team_totals t WHERE t.entity_id=a.entity_id))
   ORDER BY ordinal) FROM team_refs a),'[]'::jsonb),
 'team_related', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'entity_id',entity_id,'external_id',external_id,'external_url',external_url,
   'volume_name',volume_name,'issue_number',issue_number,'name',name,'cover_date',cover_date,'site_url',site_url,
   'comicpile_matches',comicpile_matches))
   FROM team_related_projected),'[]'::jsonb),
 'creator_refs', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'id',entity_id,'reference',reference,'total',(SELECT total FROM creator_totals t WHERE t.entity_id=a.entity_id))
   ORDER BY ordinal) FROM creator_refs a),'[]'::jsonb),
 'creator_related', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'entity_id',entity_id,'external_id',external_id,'external_url',external_url,
   'volume_name',volume_name,'issue_number',issue_number,'name',name,'cover_date',cover_date,'site_url',site_url,
   'comicpile_matches',comicpile_matches))
   FROM creator_related_projected),'[]'::jsonb)
)::text
"#
);

#[derive(Deserialize)]
struct Auth {
    password_epoch: i64,
    revoked: bool,
}

#[derive(Deserialize)]
struct Snapshot {
    auth: Option<Auth>,
    owned: bool,
    mapped: Option<Mapped>,
    #[serde(default)]
    arcs: Vec<ArcReference>,
    #[serde(default)]
    related: Vec<Related>,
    #[serde(default)]
    character_refs: Vec<EntityReference>,
    #[serde(default)]
    character_related: Vec<EntityRelated>,
    #[serde(default)]
    team_refs: Vec<EntityReference>,
    #[serde(default)]
    team_related: Vec<EntityRelated>,
    #[serde(default)]
    creator_refs: Vec<EntityReference>,
    #[serde(default)]
    creator_related: Vec<EntityRelated>,
}

#[derive(Deserialize)]
struct Mapped {
    external_id: String,
    external_url: Option<String>,
    site_url: Option<String>,
    #[serde(default)]
    publisher: Option<String>,
    series_id: Option<i64>,
    series_name: Option<String>,
    issue_number: Option<String>,
    name: Option<String>,
    description: Option<String>,
    image_url: Option<String>,
    cover_date: Option<String>,
    store_date: Option<String>,
    #[serde(default)]
    creators: Vec<Creator>,
    metadata_status: String,
    #[serde(default)]
    metron: Option<crate::metron_facts::MetronIssueFactsResponse>, // #7808
}

#[derive(Deserialize)]
struct ArcReference {
    id: i32,
    reference: Value,
    total: i32,
}

#[derive(Deserialize)]
struct EntityReference {
    id: i64,
    reference: Value,
    total: i32,
}

#[derive(Deserialize)]
struct Related {
    arc_id: i32,
    external_id: String,
    external_url: Option<String>,
    volume_name: Option<String>,
    issue_number: Option<String>,
    name: Option<String>,
    cover_date: Option<String>,
    site_url: Option<String>,
    comicpile_matches: Vec<ComicPileMatch>,
}

#[derive(Deserialize)]
struct EntityRelated {
    entity_id: i64,
    external_id: String,
    external_url: Option<String>,
    volume_name: Option<String>,
    issue_number: Option<String>,
    name: Option<String>,
    cover_date: Option<String>,
    site_url: Option<String>,
    comicpile_matches: Vec<ComicPileMatch>,
}


/// Owner-scoped local representations of a related ComicVine issue.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ComicPileMatch {
    issue_id: i32,
    thread_id: i32,
    thread_title: String,
    issue_number: String,
    status: String,
}

/// Related issue derived from a confirmed explicit story-arc relationship.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RelatedIssue {
    comicvine_issue_id: String,
    series_name: Option<String>,
    issue_number: Option<String>,
    name: Option<String>,
    cover_date: Option<String>,
    comicvine_url: Option<String>,
    comicpile_matches: Vec<ComicPileMatch>,
}

/// A provider story arc with bounded related issues and a correct total.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StoryArc {
    comicvine_arc_id: i32,
    name: String,
    comicvine_url: Option<String>,
    related_issues: Vec<RelatedIssue>,
    total_related_count: Option<i32>,
}

/// One related-comic discovery group keyed by a shared metadata entity.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RelatedDiscoveryGroup {
    kind: String,
    entity_id: i64,
    name: String,
    comicvine_url: Option<String>,
    related_issues: Vec<RelatedIssue>,
    total_related_count: Option<i32>,
}

/// Wire parity with Python's ComicVineIssueIntelligence.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct IssueIntelligence {
    comicvine_issue_id: String,
    comicvine_url: Option<String>,
    series_name: Option<String>,
    series_id: Option<i64>,
    /// Canonical series publisher from the confirmed series identity.
    publisher: Option<String>,
    issue_number: Option<String>,
    name: Option<String>,
    description: Option<String>,
    image_url: Option<String>,
    cover_date: Option<String>,
    store_date: Option<String>,
    creators: Vec<Creator>,
    story_arcs: Vec<StoryArc>,
    #[serde(default)]
    related_characters: Vec<RelatedDiscoveryGroup>,
    #[serde(default)]
    related_teams: Vec<RelatedDiscoveryGroup>,
    #[serde(default)]
    related_creators: Vec<RelatedDiscoveryGroup>,
    metadata_status: String,
    refresh_retry_after_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] metron: Option<crate::metron_facts::MetronIssueFactsResponse>, // #7808
}
/// An issue's credited creator with stable provider identity and merged roles.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct Creator {
    creator_id: Option<i64>,
    name: String,
    roles: Vec<String>,
}

impl Creator {
    /// Credited display name.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// Merged provider roles, in provider order.
    pub(crate) fn roles(&self) -> &[String] {
        &self.roles
    }
}
/// Convert a JSON value to a string if it's non-empty.
pub(crate) fn as_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Convert a JSON value to an i64 ID if possible.
fn as_id(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.parse::<i64>().ok()))
}

/// Get references from metadata, trying primary field first then fallback.
fn refs<'a>(metadata: &'a Value, primary: &str, fallback: &str) -> &'a [Value] {
    metadata
        .get(primary)
        .or_else(|| metadata.get(fallback))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Extract and merge creator credits from metadata.
///
/// Creates a unified list of creators by merging duplicate IDs while
/// preserving all roles. Uses person_credits first, then creator_credits.
pub(crate) fn creators(metadata: &Value) -> Vec<Creator> {
    let mut result: Vec<Creator> = Vec::new();
    for credit in refs(metadata, "person_credits", "creator_credits") {
        let Some(name) = as_string(&credit["name"]) else {
            continue;
        };
        let id = as_id(&credit["id"]);
        let roles: Vec<String> = as_string(&credit["role"])
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if let Some(existing) = id.and_then(|key| {
            result
                .iter_mut()
                .find(|person| person.creator_id == Some(key))
        }) {
            for role in roles {
                if !existing.roles.contains(&role) {
                    existing.roles.push(role);
                }
            }
        } else {
            result.push(Creator {
                creator_id: id,
                name,
                roles,
            });
        }
    }
    result
}


fn plain_text_str(source: &str) -> Option<String> {
    let source = source.trim();
    if source.is_empty() {
        return None;
    }
    let mut text = String::new();
    let mut in_tag = false;
    for c in source.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                text.push(' ');
            }
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    let decoded = text
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    let normalized = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    // Tag stripping inserts spaces at tag boundaries; collapse the ones that
    // landed before punctuation so HTML like "<b>danger</b>." reads cleanly.
    let normalized = normalized
        .replace(" .", ".")
        .replace(" ,", ",")
        .replace(" !", "!")
        .replace(" ?", "?")
        .replace(" :", ":")
        .replace(" ;", ";");
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}



/// Build the complete issue intelligence response from mapped data.
fn build_entity_groups(
    kind: &str,
    refs: Vec<EntityReference>,
    related: Vec<EntityRelated>,
) -> Vec<RelatedDiscoveryGroup> {
    let mut groups = Vec::new();
    for entity in refs {
        let Some(name) = as_string(&entity.reference["name"]) else {
            continue;
        };
        let mut issues: Vec<RelatedIssue> = related
            .iter()
            .filter(|item| item.entity_id == entity.id)
            .map(|item| RelatedIssue {
                comicvine_issue_id: item.external_id.clone(),
                series_name: item.volume_name.clone(),
                issue_number: item.issue_number.clone(),
                name: item.name.clone(),
                cover_date: item.cover_date.clone(),
                comicvine_url: item
                    .external_url
                    .clone()
                    .or_else(|| item.site_url.clone())
                    .filter(|url| crate::issue_cover::is_safe_external_link(url)),
                comicpile_matches: item.comicpile_matches.clone(),
            })
            .collect();
        issues.sort_by(|left, right| {
            (
                left.cover_date.as_deref().unwrap_or(""),
                left.series_name.as_deref().unwrap_or(""),
                left.issue_number.as_deref().unwrap_or(""),
            )
                .cmp(&(
                    right.cover_date.as_deref().unwrap_or(""),
                    right.series_name.as_deref().unwrap_or(""),
                    right.issue_number.as_deref().unwrap_or(""),
                ))
        });
        issues.truncate(60);
        let total = if entity.total > issues.len() as i32 {
            Some(entity.total)
        } else {
            None
        };
        groups.push(RelatedDiscoveryGroup {
            kind: kind.to_string(),
            entity_id: entity.id,
            name,
            comicvine_url: as_string(&entity.reference["site_detail_url"])
                .filter(|url| crate::issue_cover::is_safe_external_link(url)),
            related_issues: issues,
            total_related_count: total,
        });
    }
    groups
}

#[allow(clippy::too_many_arguments)]
fn response(
    mapped: Mapped,
    arcs: Vec<ArcReference>,
    related: Vec<Related>,
    character_refs: Vec<EntityReference>,
    character_related: Vec<EntityRelated>,
    team_refs: Vec<EntityReference>,
    team_related: Vec<EntityRelated>,
    creator_refs: Vec<EntityReference>,
    creator_related: Vec<EntityRelated>,
) -> IssueIntelligence {
    let mut story_arcs = Vec::new();
    for arc in arcs {
        let Some(name) = as_string(&arc.reference["name"]) else {
            continue;
        };
        let mut issues: Vec<RelatedIssue> = related
            .iter()
            .filter(|item| item.arc_id == arc.id)
            .map(|item| RelatedIssue {
                comicvine_issue_id: item.external_id.clone(),
                series_name: item.volume_name.clone(),
                issue_number: item.issue_number.clone(),
                name: item.name.clone(),
                cover_date: item.cover_date.clone(),
                comicvine_url: item
                    .external_url
                    .clone()
                    .or_else(|| item.site_url.clone())
                    .filter(|url| crate::issue_cover::is_safe_external_link(url)),
                comicpile_matches: item.comicpile_matches.clone(),
            })
            .collect();
        issues.sort_by(|left, right| {
            (
                left.cover_date.as_deref().unwrap_or(""),
                left.series_name.as_deref().unwrap_or(""),
                left.issue_number.as_deref().unwrap_or(""),
            )
                .cmp(&(
                    right.cover_date.as_deref().unwrap_or(""),
                    right.series_name.as_deref().unwrap_or(""),
                    right.issue_number.as_deref().unwrap_or(""),
                ))
        });
        issues.truncate(60);
        let total = if arc.total > issues.len() as i32 {
            Some(arc.total)
        } else {
            None
        };
        story_arcs.push(StoryArc {
            comicvine_arc_id: arc.id,
            name,
            comicvine_url: as_string(&arc.reference["site_detail_url"])
                .filter(|url| crate::issue_cover::is_safe_external_link(url)),
            related_issues: issues,
            total_related_count: total,
        });
    }
    let related_characters = build_entity_groups("character", character_refs, character_related);
    let related_teams = build_entity_groups("team", team_refs, team_related);
    let related_creators = build_entity_groups("creator", creator_refs, creator_related);
    IssueIntelligence {
        comicvine_issue_id: mapped.external_id,
        comicvine_url: mapped
            .external_url
            .clone()
            .or_else(|| mapped.site_url.clone())
            .filter(|url| crate::issue_cover::is_safe_external_link(url)),
        series_id: mapped.series_id,
        series_name: mapped.series_name,
        publisher: mapped.publisher,
        issue_number: mapped.issue_number,
        name: mapped.name,
        description: mapped.description.as_deref().and_then(plain_text_str),
        image_url: mapped.image_url,
        cover_date: mapped.cover_date,
        store_date: mapped.store_date,
        creators: mapped.creators,
        story_arcs,
        related_characters,
        related_teams,
        related_creators,
        metadata_status: mapped.metadata_status,
        refresh_retry_after_seconds: None,
        metron: mapped.metron,
    }
}

fn unauthorized(detail: &'static str) -> ApiError {
    ApiError::Unauthorized(detail.into())
}

#[derive(Deserialize, Default)]
pub struct IntelligenceQuery {
    #[serde(default)]
    include_related: bool,
}

/// Read the exact issue projection. Related discovery is explicitly requested.
#[utoipa::path(
    get,
    path = "/api/v2/issues/{issue_id}/comicvine",
    params(("issue_id"=i32,Path,description="Owner-scoped ComicPile issue id"), ("include_related"=Option<bool>,Query,description="Explicitly load related comic discovery; defaults to false")),
    tag="issues",
    responses(
        (status=200, description="Stored ComicVine intelligence, or null without a mapping",
            body=Option<IssueIntelligence>),
        (status=401, description="Invalid or revoked access token"),
        (status=404, description="Issue is not owned by the reader")
    ),
    security(("HTTPBearer"=[]))
)]
pub async fn issue_intelligence(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Path(issue_id): Path<i32>,
    Query(query): Query<IntelligenceQuery>,
) -> Result<Json<Option<IssueIntelligence>>, ApiError> {
    let username = claims.username().to_owned();
    let jti = claims.jti().to_owned();
    let epoch = claims.expected_epoch().unwrap_or(i64::MAX);
    let connection = db::checkout(&state).await?;
    let row = db::query_one_optional(
        &state,
        connection,
        if query.include_related {
            READ_SQL
        } else {
            CORE_READ_SQL
        },
        &[&username, &jti, &epoch, &issue_id, &(crate::metron_facts::MAX_RELATED_IDS as i64)],
    )
    .await?
    .ok_or_else(|| ApiError::Internal("Internal Server Error".into()))?;
    let payload: String = row.try_get(0).map_err(db::query_error)?;
    let snapshot: Snapshot = serde_json::from_str(&payload).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Invalid stored metadata".into())
    })?;
    let auth = snapshot
        .auth
        .ok_or_else(|| unauthorized("User not found"))?;
    if auth.revoked {
        return Err(unauthorized("Token has been revoked"));
    }
    if claims.expected_epoch()? < auth.password_epoch {
        return Err(unauthorized("Password changed; please sign in again."));
    }
    if !snapshot.owned {
        return Err(ApiError::NotFound("Issue not found".into()));
    }
    Ok(Json(snapshot.mapped.map(|metadata| {
        response(
            metadata,
            snapshot.arcs,
            snapshot.related,
            snapshot.character_refs,
            snapshot.character_related,
            snapshot.team_refs,
            snapshot.team_related,
            snapshot.creator_refs,
            snapshot.creator_related,
        )
    })))
}

/// Mounts `GET /api/v2/issues/{issue_id}/comicvine` from its annotated handler,
/// so the served route and the published contract are one declaration (#6761).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new().routes(utoipa_axum::routes!(issue_intelligence))
}

#[cfg(test)]
mod tests;
