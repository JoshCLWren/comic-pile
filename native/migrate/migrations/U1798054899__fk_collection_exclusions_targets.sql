-- #7598: local collection exclusion targets have real foreign keys. A deleted
-- local issue/series cannot remain an exclusion target; the exactly-one-target
-- CHECK rules out SET NULL. Provider-volume exclusions and origin_thread_id
-- (the distinction between stop-created and preexisting volume exclusions)
-- deliberately remain unchanged. Never erase or reinterpret existing orphans.
LOCK TABLE public.collection_exclusions IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_threads bigint;
    missing_issues bigint;
BEGIN
    SELECT count(*) INTO missing_threads
    FROM public.collection_exclusions ce
    WHERE ce.thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = ce.thread_id);
    SELECT count(*) INTO missing_issues
    FROM public.collection_exclusions ce
    WHERE ce.issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = ce.issue_id);
    IF missing_threads <> 0 OR missing_issues <> 0 THEN
        RAISE EXCEPTION 'collection_exclusions orphan targets: % thread_id, % issue_id; no rows changed',
            missing_threads, missing_issues;
    END IF;
END
$$;

ALTER TABLE public.collection_exclusions
    ADD CONSTRAINT collection_exclusions_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE,
    ADD CONSTRAINT collection_exclusions_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

CREATE INDEX ix_collection_exclusions_thread_id ON public.collection_exclusions(thread_id);
CREATE INDEX ix_collection_exclusions_issue_id ON public.collection_exclusions(issue_id);
COMMENT ON COLUMN public.collection_exclusions.thread_id IS NULL;
COMMENT ON COLUMN public.collection_exclusions.issue_id IS NULL;
