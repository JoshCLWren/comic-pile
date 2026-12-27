-- #7598: reading_abandonment_targets.thread_id and issue_id are real foreign
-- keys. A target names the thread or issue that was abandoned; these are owned
-- rows, so deleting the thread or issue cascades to the target record.
-- Never erase or reinterpret existing orphans: if any reference names no row,
-- stop and report the count with no rows changed, following the
-- collection-exclusions slice (#7969).
LOCK TABLE public.reading_abandonment_targets IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_threads bigint;
    missing_issues bigint;
BEGIN
    SELECT count(*) INTO missing_threads
    FROM public.reading_abandonment_targets t
    WHERE NOT EXISTS (SELECT 1 FROM public.threads th WHERE th.id = t.thread_id);
    SELECT count(*) INTO missing_issues
    FROM public.reading_abandonment_targets t
    WHERE t.issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = t.issue_id);
    IF missing_threads <> 0 OR missing_issues <> 0 THEN
        RAISE EXCEPTION 'reading_abandonment_targets orphan references: % thread_id, % issue_id; no rows changed',
            missing_threads, missing_issues;
    END IF;
END
$$;

ALTER TABLE public.reading_abandonment_targets
    ADD CONSTRAINT reading_abandonment_targets_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE,
    ADD CONSTRAINT reading_abandonment_targets_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

CREATE INDEX ix_reading_abandonment_targets_thread_id
    ON public.reading_abandonment_targets(thread_id);
CREATE INDEX ix_reading_abandonment_targets_issue_id
    ON public.reading_abandonment_targets(issue_id);
COMMENT ON COLUMN public.reading_abandonment_targets.thread_id IS NULL;
COMMENT ON COLUMN public.reading_abandonment_targets.issue_id IS NULL;
