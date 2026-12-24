-- #7598: reading abandonment operations, targets and entries name real ids
-- with no constraint. Every new reference is an owned operational link, so a
-- deleted subject cascades: an abandonment whose list, anchor issue, target
-- thread/issue or entry is gone is meaningless and is removed with it. No
-- audit row is preserved here (unlike reader_history_records), so CASCADE --
-- not SET NULL -- is the deliberate choice for each FK.
--
-- The anchor/thread/issue CHECKs already forbid NULL for the scoped rows, so
-- SET NULL would violate them; CASCADE keeps every CHECK satisfiable.

LOCK TABLE public.reading_abandonment_operations IN SHARE ROW EXCLUSIVE MODE;
LOCK TABLE public.reading_abandonment_targets IN SHARE ROW EXCLUSIVE MODE;
LOCK TABLE public.reading_abandonment_entries IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_lists bigint;
    missing_anchor_issues bigint;
    missing_target_threads bigint;
    missing_target_issues bigint;
    missing_entries bigint;
BEGIN
    SELECT count(*) INTO missing_lists
    FROM public.reading_abandonment_operations o
    WHERE NOT EXISTS (SELECT 1 FROM public.custom_cbl_lists l WHERE l.id = o.list_id);

    SELECT count(*) INTO missing_anchor_issues
    FROM public.reading_abandonment_operations o
    WHERE o.anchor_issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = o.anchor_issue_id);

    SELECT count(*) INTO missing_target_threads
    FROM public.reading_abandonment_targets t
    WHERE NOT EXISTS (SELECT 1 FROM public.threads th WHERE th.id = t.thread_id);

    SELECT count(*) INTO missing_target_issues
    FROM public.reading_abandonment_targets t
    WHERE t.issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = t.issue_id);

    SELECT count(*) INTO missing_entries
    FROM public.reading_abandonment_entries e
    WHERE NOT EXISTS (SELECT 1 FROM public.custom_cbl_entries en WHERE en.id = e.entry_id);

    IF missing_lists <> 0 OR missing_anchor_issues <> 0 OR missing_target_threads <> 0
       OR missing_target_issues <> 0 OR missing_entries <> 0 THEN
        RAISE EXCEPTION 'reading_abandonment orphan references: % lists, % anchor issues, % target threads, % target issues, % entries; no rows changed',
            missing_lists, missing_anchor_issues, missing_target_threads, missing_target_issues, missing_entries;
    END IF;
END
$$;

ALTER TABLE public.reading_abandonment_operations
    ADD CONSTRAINT reading_abandonment_operations_list_id_fkey
        FOREIGN KEY (list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE,
    ADD CONSTRAINT reading_abandonment_operations_anchor_issue_id_fkey
        FOREIGN KEY (anchor_issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

ALTER TABLE public.reading_abandonment_targets
    ADD CONSTRAINT reading_abandonment_targets_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE,
    ADD CONSTRAINT reading_abandonment_targets_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

ALTER TABLE public.reading_abandonment_entries
    ADD CONSTRAINT reading_abandonment_entries_entry_id_fkey
        FOREIGN KEY (entry_id) REFERENCES public.custom_cbl_entries(id) ON DELETE CASCADE;

CREATE INDEX ix_reading_abandonment_operations_list_id
    ON public.reading_abandonment_operations (list_id);
CREATE INDEX ix_reading_abandonment_operations_anchor_issue_id
    ON public.reading_abandonment_operations (anchor_issue_id);
CREATE INDEX ix_reading_abandonment_targets_thread_id
    ON public.reading_abandonment_targets (thread_id);
CREATE INDEX ix_reading_abandonment_targets_issue_id
    ON public.reading_abandonment_targets (issue_id);
CREATE INDEX ix_reading_abandonment_entries_entry_id
    ON public.reading_abandonment_entries (entry_id);

COMMENT ON COLUMN public.reading_abandonment_operations.list_id IS NULL;
COMMENT ON COLUMN public.reading_abandonment_operations.anchor_issue_id IS NULL;
COMMENT ON COLUMN public.reading_abandonment_targets.thread_id IS NULL;
COMMENT ON COLUMN public.reading_abandonment_targets.issue_id IS NULL;
COMMENT ON COLUMN public.reading_abandonment_entries.entry_id IS NULL;
