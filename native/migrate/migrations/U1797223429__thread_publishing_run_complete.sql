-- Reader-asserted evidence that a series' publishing run has ended (#6795).
--
-- Roll's Finish Him! face only considers a run its owner has marked finished
-- through the thread metadata correction surface (PATCH /api/v2/threads/{id}).
-- No provider we ingest reports an ended run, and completion is never inferred
-- from counts, titles, dates or reading status, so the default is false
-- ("unknown") and nothing is backfilled. Adding a column with a constant
-- default is a catalog-only change in PostgreSQL 11+.
ALTER TABLE public.threads
    ADD COLUMN IF NOT EXISTS publishing_run_complete boolean DEFAULT false NOT NULL;
