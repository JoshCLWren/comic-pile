-- #7598: collection_exclusions.origin_thread_id is a real foreign key.
-- origin_thread_id records which stop-reading call created a volume-scoped
-- exclusion. The exclusion row itself must survive thread deletion, but the
-- provenance link must not dangle; ON DELETE SET NULL keeps the exclusion and
-- drops only that provenance reference (the row then looks preexisting, which
-- is the safe/conservative default for resume). Never erase or reinterpret
-- existing orphans: if any origin_thread_id names no thread, stop and report
-- the count with no rows changed.
LOCK TABLE public.collection_exclusions IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_threads bigint;
BEGIN
    SELECT count(*) INTO missing_threads
    FROM public.collection_exclusions ce
    WHERE ce.origin_thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = ce.origin_thread_id);
    IF missing_threads <> 0 THEN
        RAISE EXCEPTION 'collection_exclusions orphan origin threads: % origin_thread_id; no rows changed',
            missing_threads;
    END IF;
END
$$;

ALTER TABLE public.collection_exclusions
    ADD CONSTRAINT collection_exclusions_origin_thread_id_fkey
        FOREIGN KEY (origin_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

CREATE INDEX ix_collection_exclusions_origin_thread_id
    ON public.collection_exclusions(origin_thread_id);
COMMENT ON COLUMN public.collection_exclusions.origin_thread_id IS NULL;
