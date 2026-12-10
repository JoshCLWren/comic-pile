SET LOCAL search_path TO pg_catalog, public;

-- A derived edition label is searchable evidence. Several distinct provider
-- identities can have the same label when local title/year data are incomplete.
ALTER TABLE global_comicvine_series_mappings
    DROP CONSTRAINT IF EXISTS uq_global_comicvine_series_edition_key;
ALTER TABLE global_comicvine_issue_mappings
    DROP CONSTRAINT IF EXISTS uq_global_comicvine_issue_edition_key;
CREATE INDEX IF NOT EXISTS ix_cv_series_edition ON global_comicvine_series_mappings(edition_key);
CREATE INDEX IF NOT EXISTS ix_cv_issue_edition ON global_comicvine_issue_mappings(edition_key);

-- Both cache representations occur in production. If they disagree, leave
-- the relationship unresolved for inspection.
CREATE OR REPLACE FUNCTION public.cached_comicvine_volume(meta json)
RETURNS text LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT CASE WHEN count(DISTINCT value) = 1 THEN min(value) END
    FROM (VALUES (meta #>> '{volume,id}'), (meta ->> 'volume_id'),
                 (meta #>> '{raw_provider_payload,volume,id}')) AS ids(value)
    WHERE value <> ''
$$;

-- Materialize cached parent identities for catalogued issues. A verified
-- provider relationship establishes a catalog record, never library ownership.
WITH parents AS (
    SELECT DISTINCT public.cached_comicvine_volume(e.metadata_json) AS external_id
    FROM global_comicvine_issue_mappings m
    JOIN external_identities e ON e.id = m.external_identity_id
    WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
)
INSERT INTO global_comicvine_series_mappings
    (identity_key, external_identity_id, edition_key, publisher_key, volume_key, provenance_source)
SELECT 'identity:comicvine:series:' || e.external_id, e.id,
       'series-edition:comicvine:' || e.external_id,
       public.normalize_comicvine_title(COALESCE(e.metadata_json->>'publisher_name',
                                                e.metadata_json->>'publisher', '')),
       e.external_id, 'cached_provider_parent'
FROM parents p JOIN external_identities e ON e.external_id = p.external_id
 AND e.provider = 'comicvine' AND e.entity_type = 'series'
WHERE NOT EXISTS (SELECT FROM global_comicvine_series_mappings m WHERE m.external_identity_id = e.id)
ON CONFLICT (external_identity_id) DO NOTHING;

UPDATE global_comicvine_issue_mappings m
SET series_mapping_id = parent.id, updated_at = now()
FROM external_identities issue
JOIN external_identities volume ON volume.provider = 'comicvine' AND volume.entity_type = 'series'
 AND volume.external_id = public.cached_comicvine_volume(issue.metadata_json)
JOIN global_comicvine_series_mappings parent ON parent.external_identity_id = volume.id
WHERE issue.provider = 'comicvine' AND issue.entity_type = 'issue'
  AND m.external_identity_id = issue.id AND m.series_mapping_id IS DISTINCT FROM parent.id;

-- Keep the competing claim, original reason and timestamps as evidence.
UPDATE global_comicvine_mapping_conflicts c SET resolved_at = now()
WHERE c.resolved_at IS NULL AND (
    EXISTS (SELECT FROM global_comicvine_series_mappings s WHERE s.id = c.winning_series_mapping_id
            AND s.external_identity_id = c.competing_external_identity_id)
 OR EXISTS (SELECT FROM global_comicvine_issue_mappings i WHERE i.id = c.winning_issue_mapping_id
            AND i.external_identity_id = c.competing_external_identity_id)
);

-- Aggregate provenance by the provider identity it actually supports. The
-- descriptive edition key is no longer a unique join key.
CREATE OR REPLACE VIEW public.global_comicvine_mapping_reconciliation_v AS
WITH claims(kind, identity_id, user_id, status) AS (
    SELECT 'series', m.external_identity_id, t.user_id, m.status
    FROM thread_external_series_mappings m JOIN threads t ON t.id = m.thread_id
    UNION ALL
    SELECT 'issue', m.external_identity_id, t.user_id, m.status
    FROM issue_external_identity_mappings m JOIN issues i ON i.id = m.issue_id
    JOIN threads t ON t.id = i.thread_id
), totals AS (
    SELECT kind, identity_id, count(*)::integer AS personal_count,
           count(DISTINCT user_id)::integer AS user_count,
           count(*) FILTER (WHERE status = 'confirmed')::integer AS confirmed,
           bool_or(user_id = 1 AND status = 'confirmed') AS owner_confirmed
    FROM claims GROUP BY kind, identity_id
), mappings(kind, id, edition_key, identity_id) AS (
    SELECT 'series', id, edition_key, external_identity_id FROM global_comicvine_series_mappings
    UNION ALL
    SELECT 'issue', id, edition_key, external_identity_id FROM global_comicvine_issue_mappings
), conflicts AS (
    SELECT mapping_kind, coalesce(winning_issue_mapping_id, winning_series_mapping_id) AS id,
           count(*)::integer AS unresolved
    FROM global_comicvine_mapping_conflicts WHERE resolved_at IS NULL GROUP BY 1, 2
)
SELECT m.kind AS mapping_kind, m.edition_key, m.id AS global_mapping_id,
       e.external_id AS winning_external_id,
       CASE WHEN t.owner_confirmed THEN ARRAY[e.external_id] ELSE '{}'::varchar[] END AS user_1_confirmed_external_ids,
       coalesce(t.owner_confirmed, false) AS retained_user_1_confirmed,
       coalesce(t.personal_count, 0) AS personal_mapping_count,
       coalesce(t.user_count, 0) AS distinct_user_count,
       coalesce(t.confirmed, 0) AS confirmed_count,
       coalesce(c.unresolved, 0) AS conflict_count
FROM mappings m JOIN external_identities e ON e.id = m.identity_id
LEFT JOIN totals t USING (kind, identity_id)
LEFT JOIN conflicts c ON c.mapping_kind = m.kind AND c.id = m.id;
