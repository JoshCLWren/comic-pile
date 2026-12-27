-- #7598: collection_exclusions.origin_thread_id is a real foreign key.
-- origin_thread_id records which stop-reading call created a volume-scoped
-- exclusion. The exclusion row itself must survive thread deletion, but the
-- provenance link must not dangle; ON DELETE SET NULL keeps the exclusion and
-- drops only that provenance reference (the row then looks preexisting, which
-- is the safe/conservative default for resume). Existing orphan links are
-- expected: threads can be removed without purging history. NULL those links
-- and report the count instead of aborting the deployment.
LOCK TABLE public.collection_exclusions IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    nullified_threads bigint;
BEGIN
    UPDATE public.collection_exclusions ce
    SET origin_thread_id = NULL
    WHERE ce.origin_thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = ce.origin_thread_id);
    GET DIAGNOSTICS nullified_threads = ROW_COUNT;
    RAISE NOTICE 'collection_exclusions nullified % orphan origin_thread_id links; exclusion rows kept',
        nullified_threads;
END
$$;

ALTER TABLE public.collection_exclusions
    ADD CONSTRAINT collection_exclusions_origin_thread_id_fkey
        FOREIGN KEY (origin_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

CREATE INDEX ix_collection_exclusions_origin_thread_id
    ON public.collection_exclusions(origin_thread_id);
COMMENT ON COLUMN public.collection_exclusions.origin_thread_id IS NULL;
