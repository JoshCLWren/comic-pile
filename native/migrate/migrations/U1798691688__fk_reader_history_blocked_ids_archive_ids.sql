-- #7598 / #8314: reader history blocked-id archive ids are real foreign keys.
--
-- These archive rows are immutable audit history: they must survive deletion of
-- the blocked thread or issue they name, so the links use ON DELETE SET NULL.
-- The archive row is preserved; only the dangling link is dropped. Each link
-- column gets a leading index (ADR R3) and the legacy: #7598 marker is removed
-- (no remaining legacy: #7598 on this family).
--
-- Orphan links (subject already deleted) are expected: the archive holds them
-- by design. Their links become NULL, matching ON DELETE SET NULL, and the
-- deployment reports how many were nullified.

LOCK TABLE public.reader_history_blocked_thread_ids IN SHARE ROW EXCLUSIVE MODE;
LOCK TABLE public.reader_history_blocked_issue_ids IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_blocked_threads bigint;
    missing_blocked_issues bigint;
BEGIN
    SELECT count(*) INTO missing_blocked_threads
    FROM public.reader_history_blocked_thread_ids b
    WHERE b.blocked_thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = b.blocked_thread_id);
    SELECT count(*) INTO missing_blocked_issues
    FROM public.reader_history_blocked_issue_ids b
    WHERE b.blocked_issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = b.blocked_issue_id);

    IF missing_blocked_threads <> 0 OR missing_blocked_issues <> 0 THEN
        RAISE EXCEPTION 'reader history blocked-id archive orphans: % blocked_thread_id, % blocked_issue_id; no rows changed',
            missing_blocked_threads, missing_blocked_issues;
    END IF;
END
$$;

ALTER TABLE public.reader_history_blocked_thread_ids
    ADD CONSTRAINT reader_history_blocked_thread_ids_blocked_thread_id_fkey
        FOREIGN KEY (blocked_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

ALTER TABLE public.reader_history_blocked_issue_ids
    ADD CONSTRAINT reader_history_blocked_issue_ids_blocked_issue_id_fkey
        FOREIGN KEY (blocked_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

CREATE INDEX ix_reader_history_blocked_thread_ids_blocked_thread_id
    ON public.reader_history_blocked_thread_ids(blocked_thread_id);
CREATE INDEX ix_reader_history_blocked_issue_ids_blocked_issue_id
    ON public.reader_history_blocked_issue_ids(blocked_issue_id);

COMMENT ON COLUMN public.reader_history_blocked_thread_ids.blocked_thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_blocked_issue_ids.blocked_issue_id IS NULL;
