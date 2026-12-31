-- #7598 / #8314: reader history correction and read-operation-item archive ids
-- are real foreign keys.
--
-- These archive rows are immutable audit history: they must survive deletion of
-- the issue, operation or thread they describe, so the links use
-- ON DELETE SET NULL. The archive row is preserved; only the dangling link is
-- dropped. Each link column gets a leading index (ADR R3) and the legacy: #7598
-- marker is removed (no remaining legacy: #7598 on this family).
--
-- Orphan links (subject already deleted) are expected: the archive holds them
-- by design. Their links become NULL, matching ON DELETE SET NULL, and the
-- deployment reports how many were nullified.

LOCK TABLE public.reader_history_metadata_corrections IN SHARE ROW EXCLUSIVE MODE;
LOCK TABLE public.reader_history_read_operation_items IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_correction_issues bigint;
    missing_operation_ids bigint;
    missing_read_item_issues bigint;
    missing_read_item_threads bigint;
BEGIN
    SELECT count(*) INTO missing_correction_issues
    FROM public.reader_history_metadata_corrections c
    WHERE c.issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = c.issue_id);
    SELECT count(*) INTO missing_operation_ids
    FROM public.reader_history_read_operation_items r
    WHERE r.operation_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issue_read_operations o WHERE o.id = r.operation_id);
    SELECT count(*) INTO missing_read_item_issues
    FROM public.reader_history_read_operation_items r
    WHERE r.issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = r.issue_id);
    SELECT count(*) INTO missing_read_item_threads
    FROM public.reader_history_read_operation_items r
    WHERE r.thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.thread_id);

    IF missing_correction_issues <> 0 OR missing_operation_ids <> 0
       OR missing_read_item_issues <> 0 OR missing_read_item_threads <> 0 THEN
        RAISE EXCEPTION 'reader history correction/read-item archive orphans: % issue_id, % operation_id, % issue_id, % thread_id; no rows changed',
            missing_correction_issues, missing_operation_ids, missing_read_item_issues, missing_read_item_threads;
    END IF;
END
$$;

ALTER TABLE public.reader_history_metadata_corrections
    ADD CONSTRAINT reader_history_metadata_corrections_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

ALTER TABLE public.reader_history_read_operation_items
    ADD CONSTRAINT reader_history_read_operation_items_operation_id_fkey
        FOREIGN KEY (operation_id) REFERENCES public.issue_read_operations(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_read_operation_items_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_read_operation_items_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

CREATE INDEX ix_reader_history_metadata_corrections_issue_id
    ON public.reader_history_metadata_corrections(issue_id);
CREATE INDEX ix_reader_history_read_operation_items_operation_id
    ON public.reader_history_read_operation_items(operation_id);
CREATE INDEX ix_reader_history_read_operation_items_issue_id
    ON public.reader_history_read_operation_items(issue_id);
CREATE INDEX ix_reader_history_read_operation_items_thread_id
    ON public.reader_history_read_operation_items(thread_id);

COMMENT ON COLUMN public.reader_history_metadata_corrections.id IS NULL;
COMMENT ON COLUMN public.reader_history_metadata_corrections.issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_metadata_corrections.created_by IS NULL;
COMMENT ON COLUMN public.reader_history_read_operation_items.id IS NULL;
COMMENT ON COLUMN public.reader_history_read_operation_items.operation_id IS NULL;
COMMENT ON COLUMN public.reader_history_read_operation_items.issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_read_operation_items.thread_id IS NULL;
