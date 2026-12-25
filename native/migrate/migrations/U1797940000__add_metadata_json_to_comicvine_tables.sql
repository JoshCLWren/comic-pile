-- #7578 (part of #7575): add `metadata_json` column to typed ComicVine tables for hot-path queries.
-- This column stores the raw JSON payload for issues and volumes, enabling the affinity
-- scoped load to read additional metadata without hitting the external_entities table.

-- Add metadata_json column to comicvine_issues
ALTER TABLE public.comicvine_issues
ADD COLUMN metadata_json jsonb;

-- Add metadata_json column to comicvine_volumes
ALTER TABLE public.comicvine_volumes
ADD COLUMN metadata_json jsonb;

-- Update the comicvine_normalize function to populate metadata_json for issues and volumes.
-- This will be done in a separate change to keep migration additive.