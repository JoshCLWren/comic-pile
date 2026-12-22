-- Drop releases.provenance_json after typed provenance tables are authoritative (#7659).
--
-- Prerequisite: #7645 (typed tables + backfill + dual write) is deployed.
-- The Rust release writer no longer dual-writes this column and no code reads it.
-- The projection trigger/function existed only to project this column into typed tables
-- and must be removed before the column can be dropped.

DO $$
DECLARE
  missing_count integer;
  sample_id integer;
BEGIN
  SELECT count(*), min(r.id)
  INTO missing_count, sample_id
  FROM public.releases r
  WHERE r.provenance_json IS NOT NULL
    AND jsonb_typeof(r.provenance_json::jsonb) = 'object'
    AND NOT EXISTS (
      SELECT 1
      FROM public.release_provenance rp
      WHERE rp.release_id = r.id
    );
  IF missing_count > 0 THEN
    RAISE EXCEPTION
      'refusing to drop releases.provenance_json: % row(s) have old data missing from new tables (first release_id=%)',
      missing_count, sample_id;
  END IF;
END
$$;

DROP TRIGGER IF EXISTS trg_releases_project_provenance ON public.releases;
DROP FUNCTION IF EXISTS public.releases_project_provenance();
DROP FUNCTION IF EXISTS public.release_provenance_project(integer, jsonb);
DROP FUNCTION IF EXISTS public.release_provenance_is_valid(jsonb);

ALTER TABLE public.releases DROP COLUMN provenance_json;
