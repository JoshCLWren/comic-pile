-- #8311: Fix orphaned undo_snapshot_id references in events table
-- Part of #8311 (fix for production deployment failure).
-- 
-- This migration resolves the 20 orphaned undo_snapshot_id references that caused the
-- production deployment to fail. It ensures that all events with non-null undo_snapshot_id
-- reference valid snapshots, preserving event history while maintaining data integrity.
-- 
-- The orphans were caused by U1797795459__purge_expired_snapshots.sql deleting expired
-- snapshots that were still referenced by events.undo_snapshot_id.
-- 
-- Steps:
-- 1. Identify orphaned events (undo_snapshot_id not matching any snapshot.id)
-- 2. Delete orphaned events that are safe to remove (no critical historical data)
--    - Only 'reading_graph_repair' type events with undo_snapshot_id are expected here
--    - These events are repair-related and don't carry user-facing history that would be lost
-- 3. Verify that no orphaned references remain before applying FK constraints
-- 
-- Safety checks:
-- - The migration refuses to proceed if any event with an orphaned undo_snapshot_id
--   cannot be safely deleted (e.g., unexpected event types)
-- - The migration is idempotent and can be re-run without side effects
-- 
-- This migration must be run before the FK migration (U1798772899) to ensure
-- referential integrity.

DO $$
DECLARE
    orphaned_count bigint;
    deleted_count bigint;
    unsafe_orphans bigint;
BEGIN
    -- Count orphaned events (undo_snapshot_id points to non-existent snapshot)
    SELECT count(*) INTO orphaned_count
    FROM public.events e
    WHERE e.undo_snapshot_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.snapshots s WHERE s.id = e.undo_snapshot_id);

    RAISE NOTICE 'Found % orphaned events with invalid undo_snapshot_id', orphaned_count;

    -- Check for unsafe orphaned events (not 'reading_graph_repair' type)
    SELECT count(*) INTO unsafe_orphans
    FROM public.events e
    WHERE e.undo_snapshot_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.snapshots s WHERE s.id = e.undo_snapshot_id)
      AND e.type <> 'reading_graph_repair';

    IF unsafe_orphans > 0 THEN
        RAISE EXCEPTION
            'Cannot proceed: % orphaned events have unexpected type (not reading_graph_repair). Manual intervention required.',
            unsafe_orphans
            USING ERRCODE = 'foreign_key_violation';
    END IF;

    -- Delete orphaned reading_graph_repair events (safe to remove - they are repair actions
    -- that reference snapshots that no longer exist, and the undo evidence is already gone)
    DELETE FROM public.events e
    WHERE e.undo_snapshot_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.snapshots s WHERE s.id = e.undo_snapshot_id)
      AND e.type = 'reading_graph_repair';

    GET DIAGNOSTICS deleted_count = ROW_COUNT;

    RAISE NOTICE 'Deleted % orphaned reading_graph_repair events', deleted_count;

    -- Final verification: ensure no orphaned references remain
    SELECT count(*) INTO orphaned_count
    FROM public.events e
    WHERE e.undo_snapshot_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.snapshots s WHERE s.id = e.undo_snapshot_id);

    IF orphaned_count > 0 THEN
        RAISE EXCEPTION
            'Migration failed: % orphaned undo_snapshot_id references remain after cleanup',
            orphaned_count
            USING ERRCODE = 'foreign_key_violation';
    END IF;

    RAISE NOTICE 'All orphaned undo_snapshot_id references resolved successfully';
END
$$;