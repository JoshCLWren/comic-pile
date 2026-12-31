-- #8333 (part of): add foreign keys for events legacy id columns.
-- Add FK constraints and leading indexes for the seven event columns
-- currently marked legacy: #8275, replacing them with proper referential
-- integrity. Each FK uses ON DELETE SET NULL so that deleting a referenced
-- thread/issue/snapshot preserves the event history row while clearing the
-- pointer. Orphans are detected before constraints are applied; if any exist
-- the migration refuses with no rows changed.
--
-- Column        → References
--   snoozed_thread_id   → public.threads(id)
--   dice_command_thread_id → public.threads(id)
--   dice_command_issue_id → public.issues(id)
--   undo_snapshot_id    → public.snapshots(id)
--   repair_prerequisite_id → public.issues(id)
--   repair_list_id      → public.issues(id)
--   repair_issue_id     → public.issues(id)

-- || orphan detection || report counts and refuse if orphans exist ||

DO
$$
DECLARE
    orphan_snoozed INTEGER;
    orphan_dice_thread INTEGER;
    orphan_dice_issue INTEGER;
    orphan_snapshot INTEGER;
    orphan_repair_prereq INTEGER;
    orphan_repair_list INTEGER;
    orphan_repair_issue INTEGER;
BEGIN
    -- snoozed_thread_id: events referencing non-existent threads
    SELECT count(*) INTO orphan_snoozed
    FROM public.events
    WHERE snoozed_thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads WHERE id = snoozed_thread_id);

    -- dice_command_thread_id: events referencing non-existent threads
    SELECT count(*) INTO orphan_dice_thread
    FROM public.events
    WHERE dice_command_thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads WHERE id = dice_command_thread_id);

    -- dice_command_issue_id: events referencing non-existent issues
    SELECT count(*) INTO orphan_dice_issue
    FROM public.events
    WHERE dice_command_issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues WHERE id = dice_command_issue_id);

    -- undo_snapshot_id: events referencing non-existent snapshots
    SELECT count(*) INTO orphan_snapshot
    FROM public.events
    WHERE undo_snapshot_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.snapshots WHERE id = undo_snapshot_id);

    -- repair_prerequisite_id: events referencing non-existent issues
    SELECT count(*) INTO orphan_repair_prereq
    FROM public.events
    WHERE repair_prerequisite_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues WHERE id = repair_prerequisite_id);

    -- repair_list_id: events referencing non-existent issues
    SELECT count(*) INTO orphan_repair_list
    FROM public.events
    WHERE repair_list_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues WHERE id = repair_list_id);

    -- repair_issue_id: events referencing non-existent issues
    SELECT count(*) INTO orphan_repair_issue
    FROM public.events
    WHERE repair_issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues WHERE id = repair_issue_id);

    -- Refuse if any orphans exist; no rows changed.
    IF orphan_snoozed > 0
       OR orphan_dice_thread > 0
       OR orphan_dice_issue > 0
       OR orphan_snapshot > 0
       OR orphan_repair_prereq > 0
       OR orphan_repair_list > 0
       OR orphan_repair_issue > 0
    THEN
        RAISE EXCEPTION 'Migration aborted: orphan references found.
snoozed_thread_id: %, dice_command_thread_id: %, dice_command_issue_id: %,
undo_snapshot_id: %, repair_prerequisite_id: %, repair_list_id: %, repair_issue_id: %',
            orphan_snoozed, orphan_dice_thread, orphan_dice_issue,
            orphan_snapshot, orphan_repair_prereq, orphan_repair_list, orphan_repair_issue;
    END IF;

    -- || add foreign key constraints ||

    ALTER TABLE public.events
        ADD CONSTRAINT fk_events_snoozed_thread_id
        FOREIGN KEY (snoozed_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

    ALTER TABLE public.events
        ADD CONSTRAINT fk_events_dice_command_thread_id
        FOREIGN KEY (dice_command_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

    ALTER TABLE public.events
        ADD CONSTRAINT fk_events_dice_command_issue_id
        FOREIGN KEY (dice_command_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

    ALTER TABLE public.events
        ADD CONSTRAINT fk_events_undo_snapshot_id
        FOREIGN KEY (undo_snapshot_id) REFERENCES public.snapshots(id) ON DELETE SET NULL;

    ALTER TABLE public.events
        ADD CONSTRAINT fk_events_repair_prerequisite_id
        FOREIGN KEY (repair_prerequisite_id) REFERENCES public.issues(id) ON DELETE SET NULL;

    ALTER TABLE public.events
        ADD CONSTRAINT fk_events_repair_list_id
        FOREIGN KEY (repair_list_id) REFERENCES public.issues(id) ON DELETE SET NULL;

    ALTER TABLE public.events
        ADD CONSTRAINT fk_events_repair_issue_id
        FOREIGN KEY (repair_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

    -- || remove legacy: #8275 column comments and add descriptive comments ||

    COMMENT ON COLUMN public.events.snoozed_thread_id IS 'references public.threads(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.events.dice_command_thread_id IS 'references public.threads(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.events.dice_command_issue_id IS 'references public.issues(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.events.undo_snapshot_id IS 'references public.snapshots(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.events.repair_prerequisite_id IS 'references public.issues(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.events.repair_list_id IS 'references public.issues(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.events.repair_issue_id IS 'references public.issues(id); ON DELETE SET NULL';

    -- || add leading indexes for every new FK column ||

    CREATE INDEX IF NOT EXISTS idx_events_snoozed_thread_id
        ON public.events (snoozed_thread_id);

    CREATE INDEX IF NOT EXISTS idx_events_dice_command_thread_id
        ON public.events (dice_command_thread_id);

    CREATE INDEX IF NOT EXISTS idx_events_dice_command_issue_id
        ON public.events (dice_command_issue_id);

    CREATE INDEX IF NOT EXISTS idx_events_undo_snapshot_id
        ON public.events (undo_snapshot_id);

    CREATE INDEX IF NOT EXISTS idx_events_repair_prerequisite_id
        ON public.events (repair_prerequisite_id);

    CREATE INDEX IF NOT EXISTS idx_events_repair_list_id
        ON public.events (repair_list_id);

    CREATE INDEX IF NOT EXISTS idx_events_repair_issue_id
        ON public.events (repair_issue_id);

    -- || also update reader_history_events_archive similarly ||

    ALTER TABLE public.reader_history_events_archive
        ADD CONSTRAINT fk_rhe_snoozed_thread_id
        FOREIGN KEY (snoozed_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

    ALTER TABLE public.reader_history_events_archive
        ADD CONSTRAINT fk_rhe_dice_command_thread_id
        FOREIGN KEY (dice_command_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

    ALTER TABLE public.reader_history_events_archive
        ADD CONSTRAINT fk_rhe_dice_command_issue_id
        FOREIGN KEY (dice_command_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

    ALTER TABLE public.reader_history_events_archive
        ADD CONSTRAINT fk_rhe_undo_snapshot_id
        FOREIGN KEY (undo_snapshot_id) REFERENCES public.snapshots(id) ON DELETE SET NULL;

    ALTER TABLE public.reader_history_events_archive
        ADD CONSTRAINT fk_rhe_repair_prerequisite_id
        FOREIGN KEY (repair_prerequisite_id) REFERENCES public.issues(id) ON DELETE SET NULL;

    ALTER TABLE public.reader_history_events_archive
        ADD CONSTRAINT fk_rhe_repair_list_id
        FOREIGN KEY (repair_list_id) REFERENCES public.issues(id) ON DELETE SET NULL;

    ALTER TABLE public.reader_history_events_archive
        ADD CONSTRAINT fk_rhe_repair_issue_id
        FOREIGN KEY (repair_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

    COMMENT ON COLUMN public.reader_history_events_archive.snoozed_thread_id IS 'references public.threads(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.reader_history_events_archive.dice_command_thread_id IS 'references public.threads(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.reader_history_events_archive.dice_command_issue_id IS 'references public.issues(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.reader_history_events_archive.undo_snapshot_id IS 'references public.snapshots(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.reader_history_events_archive.repair_prerequisite_id IS 'references public.issues(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.reader_history_events_archive.repair_list_id IS 'references public.issues(id); ON DELETE SET NULL';
    COMMENT ON COLUMN public.reader_history_events_archive.repair_issue_id IS 'references public.issues(id); ON DELETE SET NULL';

    CREATE INDEX IF NOT EXISTS idx_rhe_snoozed_thread_id
        ON public.reader_history_events_archive (snoozed_thread_id);

    CREATE INDEX IF NOT EXISTS idx_rhe_dice_command_thread_id
        ON public.reader_history_events_archive (dice_command_thread_id);

    CREATE INDEX IF NOT EXISTS idx_rhe_dice_command_issue_id
        ON public.reader_history_events_archive (dice_command_issue_id);

    CREATE INDEX IF NOT EXISTS idx_rhe_undo_snapshot_id
        ON public.reader_history_events_archive (undo_snapshot_id);

    CREATE INDEX IF NOT EXISTS idx_rhe_repair_prerequisite_id
        ON public.reader_history_events_archive (repair_prerequisite_id);

    CREATE INDEX IF NOT EXISTS idx_rhe_repair_list_id
        ON public.reader_history_events_archive (repair_list_id);

    CREATE INDEX IF NOT EXISTS idx_rhe_repair_issue_id
        ON public.reader_history_events_archive (repair_issue_id);

    RAISE NOTICE 'FK constraints, indexes, and comments applied successfully to events and reader_history_events_archive.';
END;
$$;
