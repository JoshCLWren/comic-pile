-- Reconcile only the shared source catalog; never mutate reader-owned state.
-- This body is copied into each immutable generated migration by the script.
SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended('JoshCLWren/CBL-ReadingLists', 0));

CREATE TEMP TABLE cbl_seed_lists ON COMMIT DROP AS
SELECT payload->>'path' AS source_path, payload->>'name' AS name,
       payload->>'hash' AS content_hash, (payload->>'declared')::integer AS declared_issue_count
FROM pg_temp.cbl_seed_input;
ALTER TABLE pg_temp.cbl_seed_lists ADD PRIMARY KEY (source_path);

CREATE TEMP TABLE cbl_seed_entries ON COMMIT DROP AS
SELECT i.payload->>'path' AS source_path, (b.value->>0)::integer AS position,
       b.value->>1 AS series_name, b.value->>2 AS issue_number,
       (b.value->>3)::integer AS volume_year, (b.value->>4)::integer AS publication_year,
       b.value->>5 AS series_external_id, b.value->>6 AS issue_external_id
FROM pg_temp.cbl_seed_input i
CROSS JOIN LATERAL pg_catalog.jsonb_array_elements(i.payload->'books') b(value);
ALTER TABLE pg_temp.cbl_seed_entries ADD PRIMARY KEY (source_path, position);
ANALYZE pg_temp.cbl_seed_lists;
ANALYZE pg_temp.cbl_seed_entries;

DO $$
BEGIN
    IF (SELECT count(*) FROM pg_temp.cbl_seed_metadata) <> 1
       OR (SELECT file_count FROM pg_temp.cbl_seed_metadata) <= 0
       OR (SELECT count(*) FROM pg_temp.cbl_seed_lists) <> (SELECT file_count FROM pg_temp.cbl_seed_metadata)
       OR (SELECT count(*) FROM pg_temp.cbl_seed_entries) <> (SELECT entry_count FROM pg_temp.cbl_seed_metadata)
    THEN RAISE EXCEPTION 'CBL migration input is incomplete'; END IF;
    IF EXISTS (SELECT 1 FROM public.cbl_sources WHERE repository = '/mnt/bigdata/CBL-ReadingLists')
       AND EXISTS (SELECT 1 FROM public.cbl_sources WHERE repository = 'JoshCLWren/CBL-ReadingLists')
    THEN RAISE EXCEPTION 'Both legacy and canonical CBL sources exist; refusing to merge provenance'; END IF;
END $$;

-- Preserve the original source ID and all references to it.
UPDATE public.cbl_sources SET repository = 'JoshCLWren/CBL-ReadingLists'
WHERE repository = '/mnt/bigdata/CBL-ReadingLists';
INSERT INTO public.cbl_sources (repository, revision_sha, synced_at, created_at, updated_at)
SELECT 'JoshCLWren/CBL-ReadingLists', m.revision, now(), now(), now()
FROM pg_temp.cbl_seed_metadata m
WHERE NOT EXISTS (SELECT 1 FROM public.cbl_sources WHERE repository = 'JoshCLWren/CBL-ReadingLists');
UPDATE public.cbl_sources s SET revision_sha = m.revision, synced_at = now(), updated_at = now()
FROM pg_temp.cbl_seed_metadata m
WHERE s.repository = 'JoshCLWren/CBL-ReadingLists' AND s.revision_sha IS DISTINCT FROM m.revision;

-- Keep source-list IDs stable, even when content changes or a list is restored.
UPDATE public.cbl_source_lists l
SET name = seed.name, declared_issue_count = seed.declared_issue_count,
    content_hash = seed.content_hash, revision_sha = m.revision, active = TRUE, updated_at = now()
FROM pg_temp.cbl_seed_lists seed
CROSS JOIN pg_temp.cbl_seed_metadata m
CROSS JOIN public.cbl_sources s
WHERE s.repository = 'JoshCLWren/CBL-ReadingLists' AND l.source_id = s.id
  AND l.source_path = seed.source_path
  AND (l.name, l.declared_issue_count, l.content_hash, l.active)
      IS DISTINCT FROM (seed.name, seed.declared_issue_count, seed.content_hash, TRUE);
INSERT INTO public.cbl_source_lists
    (source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
SELECT s.id, seed.source_path, seed.name, seed.declared_issue_count, seed.content_hash, m.revision, TRUE, now(), now()
FROM pg_temp.cbl_seed_lists seed
CROSS JOIN pg_temp.cbl_seed_metadata m
CROSS JOIN public.cbl_sources s
WHERE s.repository = 'JoshCLWren/CBL-ReadingLists'
  AND NOT EXISTS (SELECT 1 FROM public.cbl_source_lists l WHERE l.source_id = s.id AND l.source_path = seed.source_path);
UPDATE public.cbl_source_lists l SET active = FALSE, revision_sha = m.revision, updated_at = now()
FROM public.cbl_sources s CROSS JOIN pg_temp.cbl_seed_metadata m
WHERE s.repository = 'JoshCLWren/CBL-ReadingLists' AND l.source_id = s.id AND l.active
  AND NOT EXISTS (SELECT 1 FROM pg_temp.cbl_seed_lists seed WHERE seed.source_path = l.source_path);

-- Reuse confirmed external IDs; never overwrite existing provider metadata or mappings.
INSERT INTO public.external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
SELECT 'comicvine', wanted.entity_type, wanted.external_id, '{}'::json, now(), now()
FROM (
    SELECT 'series'::text AS entity_type, series_external_id AS external_id FROM pg_temp.cbl_seed_entries
    UNION
    SELECT 'issue'::text, issue_external_id FROM pg_temp.cbl_seed_entries
) wanted
WHERE wanted.external_id IS NOT NULL
  AND NOT EXISTS (
    SELECT 1 FROM public.external_identities e
    WHERE e.provider = 'comicvine' AND e.entity_type = wanted.entity_type AND e.external_id = wanted.external_id
  )
ON CONFLICT (provider, entity_type, external_id) DO NOTHING;

CREATE TEMP TABLE cbl_seed_resolved ON COMMIT DROP AS
SELECT l.id AS list_id, e.position, e.series_name, e.issue_number, e.volume_year, e.publication_year,
       series.id AS external_series_identity_id, issue.id AS external_issue_identity_id
FROM pg_temp.cbl_seed_entries e
JOIN public.cbl_sources s ON s.repository = 'JoshCLWren/CBL-ReadingLists'
JOIN public.cbl_source_lists l ON l.source_id = s.id AND l.source_path = e.source_path
LEFT JOIN public.external_identities series
    ON series.provider = 'comicvine' AND series.entity_type = 'series' AND series.external_id = e.series_external_id
LEFT JOIN public.external_identities issue
    ON issue.provider = 'comicvine' AND issue.entity_type = 'issue' AND issue.external_id = e.issue_external_id;
ALTER TABLE pg_temp.cbl_seed_resolved ADD PRIMARY KEY (list_id, position);
ANALYZE pg_temp.cbl_seed_resolved;

-- Existing occurrences retain their IDs; exact unchanged replays perform no persistent writes.
UPDATE public.cbl_source_entries e
SET series_name = r.series_name, issue_number = r.issue_number, volume_year = r.volume_year,
    publication_year = r.publication_year, external_series_identity_id = r.external_series_identity_id,
    external_issue_identity_id = r.external_issue_identity_id
FROM pg_temp.cbl_seed_resolved r
WHERE e.list_id = r.list_id AND e.position = r.position
  AND (e.series_name, e.issue_number, e.volume_year, e.publication_year,
       e.external_series_identity_id, e.external_issue_identity_id)
      IS DISTINCT FROM (r.series_name, r.issue_number, r.volume_year, r.publication_year,
       r.external_series_identity_id, r.external_issue_identity_id);
INSERT INTO public.cbl_source_entries
    (list_id, position, series_name, issue_number, volume_year, publication_year,
     external_series_identity_id, external_issue_identity_id, created_at)
SELECT r.list_id, r.position, r.series_name, r.issue_number, r.volume_year, r.publication_year,
       r.external_series_identity_id, r.external_issue_identity_id, now()
FROM pg_temp.cbl_seed_resolved r
WHERE NOT EXISTS (SELECT 1 FROM public.cbl_source_entries e WHERE e.list_id = r.list_id AND e.position = r.position);

-- Only obsolete positions in files still present may disappear. Removed lists retain all entries.
DELETE FROM public.cbl_source_entries e USING public.cbl_source_lists l, public.cbl_sources s, pg_temp.cbl_seed_lists seed
WHERE e.list_id = l.id AND l.source_id = s.id AND s.repository = 'JoshCLWren/CBL-ReadingLists'
  AND l.source_path = seed.source_path
  AND NOT EXISTS (SELECT 1 FROM pg_temp.cbl_seed_resolved r WHERE r.list_id = e.list_id AND r.position = e.position);

-- Verify the entire active corpus before refinery may record this migration.
DO $$
DECLARE
    expected_files bigint;
    expected_entries bigint;
    actual_files bigint;
    actual_entries bigint;
BEGIN
    SELECT file_count, entry_count INTO STRICT expected_files, expected_entries FROM pg_temp.cbl_seed_metadata;
    SELECT count(*) INTO actual_files FROM public.cbl_source_lists l JOIN public.cbl_sources s ON s.id = l.source_id
      WHERE s.repository = 'JoshCLWren/CBL-ReadingLists' AND l.active;
    SELECT count(*) INTO actual_entries FROM public.cbl_source_entries e
      JOIN public.cbl_source_lists l ON l.id = e.list_id JOIN public.cbl_sources s ON s.id = l.source_id
      WHERE s.repository = 'JoshCLWren/CBL-ReadingLists' AND l.active;
    IF actual_files <> expected_files OR actual_entries <> expected_entries
       OR EXISTS (
           SELECT 1 FROM pg_temp.cbl_seed_lists seed
           LEFT JOIN public.cbl_source_lists l ON l.source_path = seed.source_path
             AND l.source_id = (SELECT id FROM public.cbl_sources WHERE repository = 'JoshCLWren/CBL-ReadingLists')
           WHERE l.id IS NULL OR NOT l.active OR l.content_hash IS DISTINCT FROM seed.content_hash
       )
       OR EXISTS (
           SELECT 1 FROM pg_temp.cbl_seed_resolved r LEFT JOIN public.cbl_source_entries e
             ON e.list_id = r.list_id AND e.position = r.position
           WHERE e.id IS NULL OR
             (e.series_name, e.issue_number, e.volume_year, e.publication_year,
              e.external_series_identity_id, e.external_issue_identity_id)
             IS DISTINCT FROM (r.series_name, r.issue_number, r.volume_year, r.publication_year,
              r.external_series_identity_id, r.external_issue_identity_id)
       )
    THEN RAISE EXCEPTION 'CBL catalog verification failed'; END IF;
    RAISE NOTICE 'Verified complete CBL catalog: % files, % occurrences', actual_files, actual_entries;
END $$;
