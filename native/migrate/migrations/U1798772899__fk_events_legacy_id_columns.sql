-- #8311 (part of #7598): real foreign keys for the seven live `events` columns
-- still marked legacy: #7598.
--
-- Column semantics and targets (all local ids):
--   snoozed_thread_id      -> threads(id)          snoozed thread
--   dice_command_thread_id -> threads(id)          thread targeted by a dice command
--   dice_command_issue_id  -> issues(id)           issue targeted by a dice command
--   undo_snapshot_id       -> snapshots(id)        undo evidence snapshot
--   repair_prerequisite_id -> dependencies(id)     reader-authored prerequisite edge
--   repair_list_id         -> custom_cbl_lists(id) Reading List
--   repair_issue_id        -> issues(id)           Reading List entry issue
--
-- Every target is a live subject whose deletion already archives its own facts
-- into reader history; the event journal itself must preserve historical event
-- rows. Each FK therefore uses ON DELETE SET NULL: deleting the referenced row
-- keeps the event row and drops only the link. No column is owned-only.
--
-- Existing data is never rewritten or guessed at: if any of the seven columns
-- contains an orphan, report the per-column counts and abort before any index,
-- constraint, or comment change, so no rows and no schema change are applied.

LOCK TABLE public.events IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    v_snoozed_thread_id bigint;
    v_dice_command_thread_id bigint;
    v_dice_command_issue_id bigint;
    v_undo_snapshot_id bigint;
    v_repair_prerequisite_id bigint;
    v_repair_list_id bigint;
    v_repair_issue_id bigint;
BEGIN
    SELECT count(*) INTO v_snoozed_thread_id
    FROM public.events e
    WHERE e.snoozed_thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = e.snoozed_thread_id);

    SELECT count(*) INTO v_dice_command_thread_id
    FROM public.events e
    WHERE e.dice_command_thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = e.dice_command_thread_id);

    SELECT count(*) INTO v_dice_command_issue_id
    FROM public.events e
    WHERE e.dice_command_issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = e.dice_command_issue_id);

    SELECT count(*) INTO v_undo_snapshot_id
    FROM public.events e
    WHERE e.undo_snapshot_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.snapshots s WHERE s.id = e.undo_snapshot_id);

    SELECT count(*) INTO v_repair_prerequisite_id
    FROM public.events e
    WHERE e.repair_prerequisite_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.dependencies d WHERE d.id = e.repair_prerequisite_id);

    SELECT count(*) INTO v_repair_list_id
    FROM public.events e
    WHERE e.repair_list_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.custom_cbl_lists l WHERE l.id = e.repair_list_id);

    SELECT count(*) INTO v_repair_issue_id
    FROM public.events e
    WHERE e.repair_issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = e.repair_issue_id);

    IF v_snoozed_thread_id + v_dice_command_thread_id + v_dice_command_issue_id
       + v_undo_snapshot_id + v_repair_prerequisite_id + v_repair_list_id
       + v_repair_issue_id <> 0 THEN
        RAISE EXCEPTION
            'refusing #8311 events FK migration: orphan counts snoozed_thread_id=%, dice_command_thread_id=%, dice_command_issue_id=%, undo_snapshot_id=%, repair_prerequisite_id=%, repair_list_id=%, repair_issue_id=%',
            v_snoozed_thread_id, v_dice_command_thread_id, v_dice_command_issue_id,
            v_undo_snapshot_id, v_repair_prerequisite_id, v_repair_list_id, v_repair_issue_id
            USING ERRCODE = 'foreign_key_violation';
    END IF;

    RAISE NOTICE
        'events legacy id orphan check passed: snoozed_thread_id=0, dice_command_thread_id=0, dice_command_issue_id=0, undo_snapshot_id=0, repair_prerequisite_id=0, repair_list_id=0, repair_issue_id=0';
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

CREATE INDEX ix_events_snoozed_thread_id
    ON public.events(snoozed_thread_id);
CREATE INDEX ix_events_dice_command_thread_id
    ON public.events(dice_command_thread_id);
CREATE INDEX ix_events_dice_command_issue_id
    ON public.events(dice_command_issue_id);
CREATE INDEX ix_events_undo_snapshot_id
    ON public.events(undo_snapshot_id);
CREATE INDEX ix_events_repair_prerequisite_id
    ON public.events(repair_prerequisite_id);
CREATE INDEX ix_events_repair_list_id
    ON public.events(repair_list_id);
CREATE INDEX ix_events_repair_issue_id
    ON public.events(repair_issue_id);

COMMENT ON COLUMN public.events.snoozed_thread_id IS NULL;
COMMENT ON COLUMN public.events.dice_command_thread_id IS NULL;
COMMENT ON COLUMN public.events.dice_command_issue_id IS NULL;
COMMENT ON COLUMN public.events.undo_snapshot_id IS NULL;
COMMENT ON COLUMN public.events.repair_prerequisite_id IS NULL;
COMMENT ON COLUMN public.events.repair_list_id IS NULL;
COMMENT ON COLUMN public.events.repair_issue_id IS NULL;
