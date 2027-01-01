-- #8311: Clear orphaned undo_snapshot_id references in events table.
-- Part of #8311 (fix for the production deploy failure on run 53096615384).
--
-- U1798772899__fk_events_legacy_id_columns.sql refuses to run while any of the
-- seven legacy id columns contains an orphan. Production abort reported exactly
-- one unsafe column: undo_snapshot_id, with 20 orphans (all other counts were 0).
-- The snapshots those 20 rows point at no longer exist: U1797795459 purged rows
-- that were already expired or a retired snapshot_kind, and nothing else writes
-- to the `snapshots` restore points those events reference. The undo evidence is
-- therefore already unrecoverable; only the dangling link remains.
--
-- This migration drops only the dangling link, mirroring the ON DELETE SET NULL
-- policy that U1798772899 attaches to events.undo_snapshot_id: the event row and
-- its historical facts are preserved; only the dead id is cleared. No row is
-- deleted, no other column is touched, and the statement is idempotent.
--
-- Run before U1798772899 so the FK migration finds a clean table.

UPDATE public.events
   SET undo_snapshot_id = NULL
 WHERE undo_snapshot_id IS NOT NULL
   AND NOT EXISTS (
       SELECT 1 FROM public.snapshots s WHERE s.id = public.events.undo_snapshot_id
   );

-- Fail closed if anything still dangles (for example a concurrent writer raced
-- in a new orphan between the UPDATE plan and commit, which the FK migration's
-- own orphan check would then also refuse). Keeps the migration self-verifying.
DO $$
DECLARE
    remaining bigint;
BEGIN
    SELECT count(*) INTO remaining
    FROM public.events e
    WHERE e.undo_snapshot_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.snapshots s WHERE s.id = e.undo_snapshot_id);

    IF remaining <> 0 THEN
        RAISE EXCEPTION
            'undo_snapshot_id orphan cleanup incomplete: % dangling references remain',
            remaining
            USING ERRCODE = 'foreign_key_violation';
    END IF;
END
$$;
