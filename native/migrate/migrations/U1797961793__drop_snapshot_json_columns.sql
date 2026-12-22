-- #7656 Drop step: remove the retired snapshots JSON columns.
--
-- Prerequisite: #7639 copied every snapshot into typed tables and switched
-- all reads to snapshot_*_json() (which rebuilds from typed tables). The
-- code no longer writes these columns. This migration refuses to drop if any
-- snapshot row has data that was never copied into snapshot_sessions.

DO $$
DECLARE
    missing integer;
BEGIN
    SELECT count(*) INTO missing
    FROM public.snapshots AS s
    WHERE (s.thread_states IS NOT NULL OR s.session_state IS NOT NULL)
      AND NOT EXISTS (
          SELECT 1 FROM public.snapshot_sessions AS ss WHERE ss.snapshot_id = s.id
      );
    IF missing > 0 THEN
        RAISE EXCEPTION
            'refusing to drop snapshot JSON columns: % snapshot rows have old data missing from new tables',
            missing;
    END IF;
END
$$;

-- Remove the dual-write trigger/function (they reference the dropped columns).
DROP TRIGGER IF EXISTS tr_snapshots_state_tables ON public.snapshots;
DROP FUNCTION IF EXISTS public.snapshot_state_sync();

ALTER TABLE public.snapshots DROP COLUMN session_state;
ALTER TABLE public.snapshots DROP COLUMN thread_states;
