-- #6744: provenance for stop-reading-series volume exclusions. Records the
-- thread whose stop-reading call created a volume-scoped collection_exclusions
-- row, so resumeReadingSeries removes only rows a stop created and retains
-- pre-existing durable exclusions (origin NULL) it did not create. Existing
-- rows stay NULL; no provenance is fabricated or backfilled here.
ALTER TABLE public.collection_exclusions ADD COLUMN IF NOT EXISTS origin_thread_id integer;
