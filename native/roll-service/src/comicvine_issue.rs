//! Owner-scoped exact-issue ComicVine metadata and optional related discovery.
use crate::{auth::VerifiedAccessClaims, db, ApiError, AppState};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

// The only metadata_json reads that remain in this file are raw-payload
// freshness reads (raw_provider_payload completeness, date_last_updated,
// deep_metadata_refreshed_at, and the credited creator arrays) plus the
// issue-level publisher fallback, none of which typed tables represent.
// metadata-json-archive-read: raw_provider_payload drives deep-fetch
// completeness and date_last_updated freshness.
// metadata-json-archive-read: person_credits / creator_credits drive the
// no-credits metadata status and the mapped issue's creators.
// metadata-json-archive-read: deep_metadata_refreshed_at drives freshness.
// metadata-json-archive-read: issue-level publisher has no typed column
// (typed tables carry volume-level publisher_name only).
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
  SELECT ei.id AS external_identity_id,
         ei.external_id,
         ei.external_url,
         ei.provider_updated_at,
         ei.updated_at,
         -- The payload fields below come from the typed tables filled at import
         -- (#7577): comicvine_issues (issue metadata and cover), and
         -- comicvine_volumes (volume id/name and volume-level publisher). The
         -- archive reads that remain (raw_provider_payload, credited creators,
         -- deep_metadata_refreshed_at, and the issue's own publisher below) are
         -- all marked metadata-json-archive-read and limited to raw-payload
         -- freshness / the issue-level publisher that typed tables do not carry.
         jsonb_build_object(
           'name', cv.name,
           'issue_number', cv.issue_number,
           'cover_date', to_char(cv.cover_date, 'YYYY-MM-DD'),
           'store_date', to_char(cv.store_date, 'YYYY-MM-DD'),
           'description', cv.description,
           'volume', jsonb_build_object('id', cvv.comicvine_id, 'name', cvv.name),
           'image_url', cv.cover_image_url,
           'site_detail_url', cv.site_url,
           'deep_metadata_refreshed_at', ei.metadata_json::jsonb ->> 'deep_metadata_refreshed_at',
           'raw_provider_payload', ei.metadata_json::jsonb -> 'raw_provider_payload',
           'person_credits', ei.metadata_json::jsonb -> 'person_credits',
           'creator_credits', ei.metadata_json::jsonb -> 'creator_credits'
         ) AS metadata,
         COALESCE(
           (
             -- Canonical publisher from the owned thread's confirmed series
             -- identity, but only when that series is the exact issue's
             -- provider volume: volume-level publisher_name comes from the
             -- typed comicvine_volumes row filled at import.
             SELECT NULLIF(cvv2.publisher_name, '')
             FROM thread_external_series_mappings sm
             JOIN comicvine_volumes cvv2 ON cvv2.external_identity_id = sm.external_identity_id
             WHERE sm.thread_id=(SELECT thread_id FROM owned)
               AND sm.status='confirmed'
               AND cvv2.comicvine_id = cv.volume_comicvine_id
             ORDER BY sm.confidence DESC NULLS LAST, sm.id
             LIMIT 1
           ),
           -- Issue-level publisher is not represented in typed tables (only
           -- volume-level publisher_name is), so the exact issue's own
           -- publisher falls back to the archived provider payload.
           // metadata-json-archive-read: issue-level publisher has no typed
           -- column; only volume-level publisher_name is typed.
           NULLIF(CASE WHEN jsonb_typeof(ei.metadata_json::jsonb->'publisher')='object'
             THEN ei.metadata_json::jsonb->'publisher'->>'name'
             ELSE ei.metadata_json::jsonb->>'publisher' END, '')
         ) AS publisher
         -- metadata-json-archive-read: issue-level publisher has no typed
         -- column; only volume-level publisher_name is typed.
  FROM issue_external_identity_mappings iem
  JOIN external_identities ei ON ei.id=iem.external_identity_id
  JOIN owned ON owned.id=iem.issue_id
  LEFT JOIN comicvine_issues cv ON cv.external_identity_id=ei.id
  LEFT JOIN comicvine_volumes cvv ON cvv.comicvine_id=cv.volume_comicvine_id
  WHERE iem.status='confirmed' AND ei.provider='comicvine' AND ei.entity_type='issue'
  ORDER BY iem.confidence DESC NULLS LAST, ei.id LIMIT 1
), freshness AS (
  SELECT m.*,
    CASE
      WHEN NOT COALESCE(
          (m.metadata->'raw_provider_payload') ?& ARRAY[
            'id', 'name', 'issue_number', 'cover_date', 'store_date', 'image',
            'volume', 'person_credits', 'character_credits', 'team_credits',
            'story_arc_credits', 'date_last_updated'
          ], false) THEN TRUE
      -- Provider revision newer than our deep fetch: always stale.
      WHEN m.metadata->>'deep_metadata_refreshed_at' IS NOT NULL
        AND m.metadata->'raw_provider_payload'->>'date_last_updated' IS NOT NULL
        AND LEFT(replace(
          m.metadata->'raw_provider_payload'->>'date_last_updated', ' ', 'T'), 19) >
          LEFT(m.metadata->>'deep_metadata_refreshed_at', 19)
      THEN TRUE
      -- A deep response with empty creator_credits / person_credits is a
      -- genuine fetch but is not permanently healthy: recheck after 7 days,
      -- materially sooner than the 30-day window for complete rows, so a
      -- late-arriving or repaired provider roster is picked up without a
      -- hot loop. Malformed/absent credit arrays count as empty (safe: a
      -- repair is enqueued rather than suppressing it). Mirrors
      -- comicvine_provider::needs_provider_fetch exactly.
      WHEN m.provider_updated_at IS NOT NULL THEN
        (m.metadata->'raw_provider_payload'->>'date_last_updated' IS NOT NULL
          AND LEFT(replace(
            m.metadata->'raw_provider_payload'->>'date_last_updated', ' ', 'T'), 19) <
          to_char(m.provider_updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS'))
        OR (
          NOT (
            (jsonb_typeof(COALESCE(m.metadata->'creator_credits', '[]'::jsonb)) = 'array'
              AND jsonb_array_length(CASE WHEN jsonb_typeof(m.metadata->'creator_credits') = 'array' THEN m.metadata->'creator_credits' ELSE '[]'::jsonb END) > 0)
            OR (jsonb_typeof(m.metadata->'raw_provider_payload'->'person_credits') = 'array'
              AND jsonb_array_length(CASE WHEN jsonb_typeof(m.metadata->'raw_provider_payload'->'person_credits') = 'array' THEN m.metadata->'raw_provider_payload'->'person_credits' ELSE '[]'::jsonb END) > 0)
          )
          AND m.metadata->>'deep_metadata_refreshed_at' IS NOT NULL
          AND LEFT(m.metadata->>'deep_metadata_refreshed_at', 19) <= to_char((now() AT TIME ZONE 'UTC') - interval '7 days', 'YYYY-MM-DD"T"HH24:MI:SS')
        )
        OR (
          NOT (
            (jsonb_typeof(COALESCE(m.metadata->'creator_credits', '[]'::jsonb)) = 'array'
              AND jsonb_array_length(CASE WHEN jsonb_typeof(m.metadata->'creator_credits') = 'array' THEN m.metadata->'creator_credits' ELSE '[]'::jsonb END) > 0)
            OR (jsonb_typeof(m.metadata->'raw_provider_payload'->'person_credits') = 'array'
              AND jsonb_array_length(CASE WHEN jsonb_typeof(m.metadata->'raw_provider_payload'->'person_credits') = 'array' THEN m.metadata->'raw_provider_payload'->'person_credits' ELSE '[]'::jsonb END) > 0)
          )
          AND m.metadata->>'deep_metadata_refreshed_at' IS NULL
        )
        OR (
          m.metadata->>'deep_metadata_refreshed_at' IS NOT NULL
          AND LEFT(m.metadata->>'deep_metadata_refreshed_at', 19) <= to_char((now() AT TIME ZONE 'UTC') - interval '30 days', 'YYYY-MM-DD"T"HH24:MI:SS')
        )
      ELSE
        (
          NOT (
            (jsonb_typeof(COALESCE(m.metadata->'creator_credits', '[]'::jsonb)) = 'array'
              AND jsonb_array_length(CASE WHEN jsonb_typeof(m.metadata->'creator_credits') = 'array' THEN m.metadata->'creator_credits' ELSE '[]'::jsonb END) > 0)
            OR (jsonb_typeof(m.metadata->'raw_provider_payload'->'person_credits') = 'array'
              AND jsonb_array_length(CASE WHEN jsonb_typeof(m.metadata->'raw_provider_payload'->'person_credits') = 'array' THEN m.metadata->'raw_provider_payload'->'person_credits' ELSE '[]'::jsonb END) > 0)
          )
          AND m.updated_at <= now()-interval '7 days'
        )
        OR (
          m.metadata->>'deep_metadata_refreshed_at' IS NOT NULL
          AND LEFT(m.metadata->>'deep_metadata_refreshed_at', 19) <= to_char((now() AT TIME ZONE 'UTC') - interval '30 days', 'YYYY-MM-DD"T"HH24:MI:SS')
        )
        OR (
          NOT (
            (jsonb_typeof(COALESCE(m.metadata->'creator_credits', '[]'::jsonb)) = 'array'
              AND jsonb_array_length(CASE WHEN jsonb_typeof(m.metadata->'creator_credits') = 'array' THEN m.metadata->'creator_credits' ELSE '[]'::jsonb END) > 0)
            OR (jsonb_typeof(m.metadata->'raw_provider_payload'->'person_credits') = 'array'
              AND jsonb_array_length(CASE WHEN jsonb_typeof(m.metadata->'raw_provider_payload'->'person_credits') = 'array' THEN m.metadata->'raw_provider_payload'->'person_credits' ELSE '[]'::jsonb END) > 0)
          )
          AND m.metadata->>'deep_metadata_refreshed_at' IS NULL
        )
    END AS needs_repair
  FROM mapped m
 )"# };
}

const CORE_READ_SQL: &str = concat!(
    metadata_ctes!(),
    r#"
SELECT jsonb_build_object(
 'auth', (SELECT jsonb_build_object('password_epoch',password_epoch,'revoked',revoked) FROM auth),
 'owned', EXISTS(SELECT 1 FROM owned),
 'mapped', (SELECT jsonb_build_object(
   'external_id',external_id,'external_url',external_url,
   'metadata',metadata, 'needs_repair',needs_repair,
   'publisher',publisher) FROM freshness)
)::text
"#
);

const READ_SQL: &str = concat!(
    metadata_ctes!(),
    r#", arc_refs AS (
  SELECT ie.comicvine_id::int AS arc_id,
         jsonb_build_object(
           'id', ie.comicvine_id,
           'name', ent.name,
           'site_detail_url', ent.site_url
         ) AS reference
  FROM mapped m
  JOIN comicvine_issue_entities ie ON ie.issue_external_identity_id = m.external_identity_id
    AND ie.kind = 'story_arc'
  JOIN comicvine_entities ent ON ent.kind = 'story_arc' AND ent.comicvine_id = ie.comicvine_id
  ORDER BY ie.comicvine_id
  LIMIT 10
), related AS (
  SELECT a.arc_id,
         ei.id AS identity_id,
         ei.external_id,
         ei.external_url,
         jsonb_build_object(
           'name', cv.name,
           'issue_number', cv.issue_number,
           'cover_date', to_char(cv.cover_date, 'YYYY-MM-DD'),
           'store_date', to_char(cv.store_date, 'YYYY-MM-DD'),
           'description', cv.description,
           'volume', jsonb_build_object('id', cvv.comicvine_id, 'name', cvv.name),
           'site_detail_url', cv.site_url
         ) AS metadata
  FROM arc_refs a
  CROSS JOIN mapped m
  JOIN comicvine_issue_entities ie ON ie.kind = 'story_arc' AND ie.comicvine_id = a.arc_id
    AND ie.issue_external_identity_id <> m.external_identity_id
  JOIN external_identities ei ON ei.id = ie.issue_external_identity_id
    AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
  LEFT JOIN comicvine_issues cv ON cv.external_identity_id = ei.id
  LEFT JOIN comicvine_volumes cvv ON cvv.comicvine_id = cv.volume_comicvine_id
  ORDER BY ei.external_id, ei.id
  LIMIT 60
), related_projected AS (
  SELECT r.arc_id, r.external_id, r.external_url, r.metadata,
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
     FROM external_identities ei
     CROSS JOIN mapped m
     WHERE ei.provider='comicvine' AND ei.entity_type='issue'
       AND ei.external_id<>m.external_id AND (
         ei.metadata_json::jsonb @> jsonb_build_object('story_arc_credits',
           jsonb_build_array(jsonb_build_object('id',a.arc_id)))
         OR ei.metadata_json::jsonb @> jsonb_build_object('story_arcs',
           jsonb_build_array(jsonb_build_object('id',a.arc_id)))
       )) AS total
  FROM arc_refs a
), character_refs AS (
  SELECT entity_id, reference, ordinality FROM (
    SELECT DISTINCT ON ((ref.value->>'id')::bigint)
           (ref.value->>'id')::bigint AS entity_id,
           ref.value AS reference, ref.ordinality
    FROM mapped m
    CROSS JOIN LATERAL jsonb_array_elements(
      CASE WHEN jsonb_typeof(COALESCE(m.metadata->'character_credits',m.metadata->'characters'))='array'
      THEN COALESCE(m.metadata->'character_credits',m.metadata->'characters')
      ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS ref(value, ordinality)
    WHERE (ref.value->>'id') ~ '^[0-9]{1,18}$'
    ORDER BY (ref.value->>'id')::bigint, ref.ordinality
  ) distinct_refs
  ORDER BY ordinality LIMIT 10
), character_related AS (
  SELECT a.entity_id, e.id AS identity_id, e.external_id, e.external_url,
         e.metadata_json::jsonb AS metadata
  FROM character_refs a
  CROSS JOIN mapped m
  JOIN LATERAL (
    SELECT ei.id, ei.external_id, ei.external_url, ei.metadata_json
    FROM external_identities ei
    WHERE ei.provider='comicvine' AND ei.entity_type='issue'
      AND ei.external_id<>m.external_id AND (
        ei.metadata_json::jsonb @> jsonb_build_object('character_credits',
          jsonb_build_array(jsonb_build_object('id',a.entity_id)))
        OR ei.metadata_json::jsonb @> jsonb_build_object('characters',
          jsonb_build_array(jsonb_build_object('id',a.entity_id)))
      )
    ORDER BY ei.external_id, ei.id LIMIT 60
  ) e ON true
), character_related_projected AS (
  SELECT r.entity_id, r.external_id, r.external_url, r.metadata,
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
     FROM external_identities ei
     CROSS JOIN mapped m
     WHERE ei.provider='comicvine' AND ei.entity_type='issue'
       AND ei.external_id<>m.external_id AND (
         ei.metadata_json::jsonb @> jsonb_build_object('character_credits',
           jsonb_build_array(jsonb_build_object('id',a.entity_id)))
         OR ei.metadata_json::jsonb @> jsonb_build_object('characters',
           jsonb_build_array(jsonb_build_object('id',a.entity_id)))
       )) AS total
  FROM character_refs a
), team_refs AS (
  SELECT entity_id, reference, ordinality FROM (
    SELECT DISTINCT ON ((ref.value->>'id')::bigint)
           (ref.value->>'id')::bigint AS entity_id,
           ref.value AS reference, ref.ordinality
    FROM mapped m
    CROSS JOIN LATERAL jsonb_array_elements(
      CASE WHEN jsonb_typeof(COALESCE(m.metadata->'team_credits',m.metadata->'teams'))='array'
      THEN COALESCE(m.metadata->'team_credits',m.metadata->'teams')
      ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS ref(value, ordinality)
    WHERE (ref.value->>'id') ~ '^[0-9]{1,18}$'
    ORDER BY (ref.value->>'id')::bigint, ref.ordinality
  ) distinct_refs
  ORDER BY ordinality LIMIT 10
), team_related AS (
  SELECT a.entity_id, e.id AS identity_id, e.external_id, e.external_url,
         e.metadata_json::jsonb AS metadata
  FROM team_refs a
  CROSS JOIN mapped m
  JOIN LATERAL (
    SELECT ei.id, ei.external_id, ei.external_url, ei.metadata_json
    FROM external_identities ei
    WHERE ei.provider='comicvine' AND ei.entity_type='issue'
      AND ei.external_id<>m.external_id AND (
        ei.metadata_json::jsonb @> jsonb_build_object('team_credits',
          jsonb_build_array(jsonb_build_object('id',a.entity_id)))
        OR ei.metadata_json::jsonb @> jsonb_build_object('teams',
          jsonb_build_array(jsonb_build_object('id',a.entity_id)))
      )
    ORDER BY ei.external_id, ei.id LIMIT 60
  ) e ON true
), team_related_projected AS (
  SELECT r.entity_id, r.external_id, r.external_url, r.metadata,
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
     FROM external_identities ei
     CROSS JOIN mapped m
     WHERE ei.provider='comicvine' AND ei.entity_type='issue'
       AND ei.external_id<>m.external_id AND (
         ei.metadata_json::jsonb @> jsonb_build_object('team_credits',
           jsonb_build_array(jsonb_build_object('id',a.entity_id)))
         OR ei.metadata_json::jsonb @> jsonb_build_object('teams',
           jsonb_build_array(jsonb_build_object('id',a.entity_id)))
       )) AS total
  FROM team_refs a
), creator_refs AS (
  SELECT entity_id, reference, ordinality FROM (
    SELECT DISTINCT ON ((ref.value->>'id')::bigint)
           (ref.value->>'id')::bigint AS entity_id,
           ref.value AS reference, ref.ordinality
    FROM mapped m
    CROSS JOIN LATERAL jsonb_array_elements(
      CASE WHEN jsonb_typeof(COALESCE(m.metadata->'creator_credits',m.metadata->'person_credits'))='array'
      THEN COALESCE(m.metadata->'creator_credits',m.metadata->'person_credits')
      ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS ref(value, ordinality)
    WHERE (ref.value->>'id') ~ '^[0-9]{1,18}$'
    ORDER BY (ref.value->>'id')::bigint, ref.ordinality
  ) distinct_refs
  ORDER BY ordinality LIMIT 10
), creator_related AS (
  SELECT a.entity_id, e.id AS identity_id, e.external_id, e.external_url,
         e.metadata_json::jsonb AS metadata
  FROM creator_refs a
  CROSS JOIN mapped m
  JOIN LATERAL (
    SELECT ei.id, ei.external_id, ei.external_url, ei.metadata_json
    FROM external_identities ei
    WHERE ei.provider='comicvine' AND ei.entity_type='issue'
      AND ei.external_id<>m.external_id AND (
        ei.metadata_json::jsonb @> jsonb_build_object('creator_credits',
          jsonb_build_array(jsonb_build_object('id',a.entity_id)))
        OR ei.metadata_json::jsonb @> jsonb_build_object('person_credits',
          jsonb_build_array(jsonb_build_object('id',a.entity_id)))
      )
    ORDER BY ei.external_id, ei.id LIMIT 60
  ) e ON true
), creator_related_projected AS (
  SELECT r.entity_id, r.external_id, r.external_url, r.metadata,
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
     FROM external_identities ei
     CROSS JOIN mapped m
     WHERE ei.provider='comicvine' AND ei.entity_type='issue'
       AND ei.external_id<>m.external_id AND (
         ei.metadata_json::jsonb @> jsonb_build_object('creator_credits',
           jsonb_build_array(jsonb_build_object('id',a.entity_id)))
         OR ei.metadata_json::jsonb @> jsonb_build_object('person_credits',
           jsonb_build_array(jsonb_build_object('id',a.entity_id)))
       )) AS total
  FROM creator_refs a
)
SELECT jsonb_build_object(
 'auth', (SELECT jsonb_build_object('password_epoch',password_epoch,'revoked',revoked) FROM auth),
 'owned', EXISTS(SELECT 1 FROM owned),
 'mapped', (SELECT jsonb_build_object(
   'external_id',external_id,'external_url',external_url,
   'metadata',metadata, 'needs_repair',needs_repair,
   'publisher',publisher) FROM freshness),
 'arcs', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'id',arc_id,'reference',reference,'total',(SELECT total FROM arc_totals t WHERE t.arc_id=a.arc_id))
   ORDER BY ordinality) FROM arc_refs a),'[]'::jsonb),
 'related', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'arc_id',arc_id,'external_id',external_id,'external_url',external_url,
   'metadata',metadata,'comicpile_matches',comicpile_matches))
   FROM related_projected),'[]'::jsonb),
 'character_refs', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'id',entity_id,'reference',reference,'total',(SELECT total FROM character_totals t WHERE t.entity_id=a.entity_id))
   ORDER BY ordinality) FROM character_refs a),'[]'::jsonb),
 'character_related', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'entity_id',entity_id,'external_id',external_id,'external_url',external_url,
   'metadata',metadata,'comicpile_matches',comicpile_matches))
   FROM character_related_projected),'[]'::jsonb),
 'team_refs', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'id',entity_id,'reference',reference,'total',(SELECT total FROM team_totals t WHERE t.entity_id=a.entity_id))
   ORDER BY ordinality) FROM team_refs a),'[]'::jsonb),
 'team_related', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'entity_id',entity_id,'external_id',external_id,'external_url',external_url,
   'metadata',metadata,'comicpile_matches',comicpile_matches))
   FROM team_related_projected),'[]'::jsonb),
 'creator_refs', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'id',entity_id,'reference',reference,'total',(SELECT total FROM creator_totals t WHERE t.entity_id=a.entity_id))
   ORDER BY ordinality) FROM creator_refs a),'[]'::jsonb),
 'creator_related', COALESCE((SELECT jsonb_agg(jsonb_build_object(
   'entity_id',entity_id,'external_id',external_id,'external_url',external_url,
   'metadata',metadata,'comicpile_matches',comicpile_matches))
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
    metadata: Value,
    /// Canonical publisher from the owned thread's confirmed series identity.
    #[serde(default)]
    publisher: Option<String>,
    /// Derived from metadata freshness only. No ledger row is read or written
    /// by this path: hydration is request-driven (explicit Retry), never queued.
    needs_repair: bool,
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
    metadata: Value,
    comicpile_matches: Vec<ComicPileMatch>,
}

#[derive(Deserialize)]
struct EntityRelated {
    entity_id: i64,
    external_id: String,
    external_url: Option<String>,
    metadata: Value,
    comicpile_matches: Vec<ComicPileMatch>,
}

/// An issue's credited creator with stable provider identity and merged roles.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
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

/// Extract series ID and name from metadata.
///
/// Handles both modern volume object format and legacy volume_id fields.
fn series(metadata: &Value) -> (Option<i64>, Option<String>) {
    if metadata["volume"].is_object() {
        (
            as_id(&metadata["volume"]["id"]),
            as_string(&metadata["volume"]["name"]),
        )
    } else {
        (
            as_id(&metadata["volume_id"]),
            as_string(&metadata["volume_name"]),
        )
    }
}

/// Extract the best available image URL from metadata.
///
/// Tries image_url, primary_image, then various image sizes in order of preference.
fn image(metadata: &Value) -> Option<String> {
    let image_keys = [
        "original_url",
        "super_url",
        "screen_large_url",
        "medium_url",
        "screen_url",
        "small_url",
        "thumb_url",
        "tiny_url",
        "icon_url",
    ];
    as_string(&metadata["image_url"])
        .or_else(|| as_string(&metadata["primary_image"]))
        .or_else(|| {
            image_keys
                .iter()
                .find_map(|key| as_string(&metadata["image"][*key]))
        })
        .or_else(|| {
            let raw = &metadata["raw_provider_payload"];
            image_keys
                .iter()
                .find_map(|key| as_string(&raw["image"][*key]))
                .or_else(|| as_string(&raw["image_url"]))
                .or_else(|| as_string(&raw["primary_image"]))
        })
}

/// Convert HTML text to plain text by removing tags and decoding entities.
///
/// Strips HTML tags, decodes HTML entities, and normalizes whitespace.
/// Returns None if the result is empty.
fn plain_text(value: &Value) -> Option<String> {
    let source = value.as_str()?.trim();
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
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

/// Determine the metadata status from freshness and content only.
///
/// There is no queue state to report: a confirmed issue whose stored metadata
/// is stale is `needs_hydration`, which permits a bounded exact-issue hydration.
/// No retry delay is emitted by a stored read.
fn status(mapped: &Mapped) -> (String, Option<i64>) {
    if mapped.needs_repair {
        return ("needs_hydration".into(), None);
    }
    let raw = &mapped.metadata["raw_provider_payload"];
    let deep = [
        "id",
        "name",
        "issue_number",
        "cover_date",
        "store_date",
        "image",
        "volume",
        "person_credits",
        "character_credits",
        "team_credits",
        "story_arc_credits",
        "date_last_updated",
    ]
    .iter()
    .all(|key| raw.get(*key).is_some());
    if !deep {
        ("not_deep_fetched".into(), None)
    } else if creators(&mapped.metadata).is_empty() {
        ("deep_fetched_no_credits".into(), None)
    } else {
        ("complete".into(), None)
    }
}

/// Build the complete issue intelligence response from mapped data.
///
/// Constructs the IssueIntelligence struct by processing metadata,
/// story arcs, and related issues. Sorts and limits related issues.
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
            .map(|item| {
                let (_, series_name) = series(&item.metadata);
                RelatedIssue {
                    comicvine_issue_id: item.external_id.clone(),
                    series_name,
                    issue_number: as_string(&item.metadata["issue_number"]),
                    name: as_string(&item.metadata["name"]),
                    cover_date: as_string(&item.metadata["cover_date"]),
                    comicvine_url: item
                        .external_url
                        .clone()
                        .or_else(|| as_string(&item.metadata["site_detail_url"]))
                        .filter(|url| crate::issue_cover::is_safe_external_link(url)),
                    comicpile_matches: item.comicpile_matches.clone(),
                }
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
            .map(|item| {
                let (_, series_name) = series(&item.metadata);
                RelatedIssue {
                    comicvine_issue_id: item.external_id.clone(),
                    series_name,
                    issue_number: as_string(&item.metadata["issue_number"]),
                    name: as_string(&item.metadata["name"]),
                    cover_date: as_string(&item.metadata["cover_date"]),
                    comicvine_url: item
                        .external_url
                        .clone()
                        .or_else(|| as_string(&item.metadata["site_detail_url"]))
                        .filter(|url| crate::issue_cover::is_safe_external_link(url)),
                    comicpile_matches: item.comicpile_matches.clone(),
                }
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
    let (series_id, series_name) = series(&mapped.metadata);
    let (metadata_status, refresh_retry_after_seconds) = status(&mapped);
    IssueIntelligence {
        comicvine_issue_id: mapped.external_id,
        comicvine_url: mapped
            .external_url
            .clone()
            .or_else(|| as_string(&mapped.metadata["site_detail_url"]))
            .filter(|url| crate::issue_cover::is_safe_external_link(url)),
        series_id,
        series_name,
        publisher: mapped.publisher,
        issue_number: as_string(&mapped.metadata["issue_number"]),
        name: as_string(&mapped.metadata["name"]),
        description: plain_text(&mapped.metadata["description"]),
        image_url: image(&mapped.metadata),
        cover_date: as_string(&mapped.metadata["cover_date"]),
        store_date: as_string(&mapped.metadata["store_date"]),
        creators: creators(&mapped.metadata),
        story_arcs,
        related_characters,
        related_teams,
        related_creators,
        metadata_status,
        refresh_retry_after_seconds,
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
        &[&username, &jti, &epoch, &issue_id],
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
