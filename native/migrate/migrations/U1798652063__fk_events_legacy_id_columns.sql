-- #8311 (part of #7598): add real FKs for the seven events legacy id columns
-- and remove their legacy: #7598 markers.
--
-- All seven columns are historical context references on the events audit
-- table. Event history must survive deletion of the referenced subject, so
-- every link uses ON DELETE SET NULL: the row is preserved, only the dangling
-- link is dropped.
--
-- Targets:
--   snoozed_thread_id       -> threads.id          (thread that was snoozed)
--   dice_command_thread_id  -> threads.id          (thread for a dice command)
--   dice_command_issue_id   -> issues.id           (issue for a dice command)
--   undo_snapshot_id        -> snapshots.id        (snapshot for an undo)
--   repair_prerequisite_id  -> dependencies.id     (reader-authored prerequisite)
--   repair_list_id          -> custom_cbl_lists.id (reading list in a repair)
--   repair_issue_id         -> issues.id           (issue in a repair entry)
--
-- Every id column is int4 and every referenced primary key is int4, so no
-- cast is needed. Orphans are detected below: the migration refuses (no rows
-- changed) when existing data cannot be constrained safely.

LOCK TABLE public.events IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    orphan_snoozed_thread bigint;
    orphan_dice_command_thread bigint;
    orphan_dice_command_issue bigint;
    orphan_undo_snapshot bigint;
    orphan_repair_prerequisite bigint;
    orphan_repair_list bigint;
    orphan_repair_issue bigint;
BEGIN
    SELECT count(*) INTO orphan_snoozed_thread
    FROM public.events e
    WHERE e.snoozed_thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = e.snoozed_thread_id);

    SELECT count(*) INTO orphan_dice_command_thread
    FROM public.events e
    WHERE e.dice_command_thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = e.dice_command_thread_id);

    SELECT count(*) INTO orphan_dice_command_issue
    FROM public.events e
    WHERE e.dice_command_issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = e.dice_command_issue_id);

    SELECT count(*) INTO orphan_undo_snapshot
    FROM public.events e
    WHERE e.undo_snapshot_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.snapshots s WHERE s.id = e.undo_snapshot_id);

    SELECT count(*) INTO orphan_repair_prerequisite
    FROM public.events e
    WHERE e.repair_prerequisite_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.dependencies d WHERE d.id = e.repair_prerequisite_id);

    SELECT count(*) INTO orphan_repair_list
    FROM public.events e
    WHERE e.repair_list_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.custom_cbl_lists l WHERE l.id = e.repair_list_id);

    SELECT count(*) INTO orphan_repair_issue
    FROM public.events e
    WHERE e.repair_issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = e.repair_issue_id);

    RAISE NOTICE 'events legacy id column orphans: snoozed_thread_id=%, dice_command_thread_id=%, dice_command_issue_id=%, undo_snapshot_id=%, repair_prerequisite_id=%, repair_list_id=%, repair_issue_id=%',
        orphan_snoozed_thread, orphan_dice_command_thread, orphan_dice_command_issue,
        orphan_undo_snapshot, orphan_repair_prerequisite, orphan_repair_list, orphan_repair_issue;

    IF orphan_snoozed_thread > 0
       OR orphan_dice_command_thread > 0
       OR orphan_dice_command_issue > 0
       OR orphan_undo_snapshot > 0
       OR orphan_repair_prerequisite > 0
       OR orphan_repair_list > 0
       OR orphan_repair_issue > 0 THEN
        RAISE EXCEPTION
            'events legacy id columns have orphaned references; refusing to add FKs without changing rows'
            USING ERRCODE = 'restrict_violation';
    END IF;
END
$$;

ALTER TABLE public.events
    ADD CONSTRAINT events_snoozed_thread_id_fkey
        FOREIGN KEY (snoozed_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT events_dice_command_thread_id_fkey
        FOREIGN KEY (dice_command_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT events_dice_command_issue_id_fkey
        FOREIGN KEY (dice_command_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT events_undo_snapshot_id_fkey
        FOREIGN KEY (undo_snapshot_id) REFERENCES public.snapshots(id) ON DELETE SET NULL,
    ADD CONSTRAINT events_repair_prerequisite_id_fkey
        FOREIGN KEY (repair_prerequisite_id) REFERENCES public.dependencies(id) ON DELETE SET NULL,
    ADD CONSTRAINT events_repair_list_id_fkey
        FOREIGN KEY (repair_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE SET NULL,
    ADD CONSTRAINT events_repair_issue_id_fkey
        FOREIGN KEY (repair_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

CREATE INDEX ix_events_snoozed_thread_id_fk
    ON public.events(snoozed_thread_id);
CREATE INDEX ix_events_dice_command_thread_id_fk
    ON public.events(dice_command_thread_id);
CREATE INDEX ix_events_dice_command_issue_id_fk
    ON public.events(dice_command_issue_id);
CREATE INDEX ix_events_undo_snapshot_id_fk
    ON public.events(undo_snapshot_id);
CREATE INDEX ix_events_repair_prerequisite_id_fk
    ON public.events(repair_prerequisite_id);
CREATE INDEX ix_events_repair_list_id_fk
    ON public.events(repair_list_id);
CREATE INDEX ix_events_repair_issue_id_fk
    ON public.events(repair_issue_id);

COMMENT ON COLUMN public.events.snoozed_thread_id IS NULL;
COMMENT ON COLUMN public.events.dice_command_thread_id IS NULL;
COMMENT ON COLUMN public.events.dice_command_issue_id IS NULL;
COMMENT ON COLUMN public.events.undo_snapshot_id IS NULL;
COMMENT ON Column public.events.repair_prerequisite_id IS NULL;
COMMENT ON Column public.events.repair_list_id IS NULL;
COMMENT ON Column public.events.repair_issue_id IS NULL;
