-- #7596 release 2: drop retired checkpoint storage.
--
-- Release 1 (#8035, live) removed checkpoint behavior from the UI/API/backend,
-- stopped reading and writing checkpoint columns/tables, and made snapshot
-- read/copy functions ignore checkpoint keys. Production held no checkpoint
-- flag or target anywhere, including saved copies. This migration removes the
-- now-unused checkpoint storage only after proving no real checkpoint data
-- would be lost.
--
-- Guard: stop if any row carries a real checkpoint value or target.
DO $$
DECLARE
    v_count bigint;
BEGIN
    SELECT count(*) INTO v_count
    FROM public.custom_cbl_entries
    WHERE is_checkpoint IS DISTINCT FROM false
       OR checkpoint_target_issue_ids::jsonb IS DISTINCT FROM '[]'::jsonb;
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7596: custom_cbl_entries has % row(s) with real checkpoint data; refusing to drop storage', v_count;
    END IF;

    SELECT count(*) INTO v_count
    FROM public.global_cbl_definition_entries
    WHERE is_checkpoint IS DISTINCT FROM false
       OR checkpoint_target_issue_ids::jsonb IS DISTINCT FROM '[]'::jsonb;
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7596: global_cbl_definition_entries has % row(s) with real checkpoint data; refusing to drop storage', v_count;
    END IF;

    SELECT count(*) INTO v_count
    FROM public.cbl_replacement_state_entries
    WHERE is_checkpoint IS DISTINCT FROM false;
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7596: cbl_replacement_state_entries has % row(s) with real checkpoint data; refusing to drop storage', v_count;
    END IF;

    SELECT count(*) INTO v_count FROM public.cbl_replacement_state_checkpoint_targets;
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7596: cbl_replacement_state_checkpoint_targets has % row(s); refusing to drop storage', v_count;
    END IF;

    SELECT count(*) INTO v_count
    FROM public.global_cbl_personal_snapshot_sequence_entries
    WHERE is_checkpoint IS DISTINCT FROM false;
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7596: global_cbl_personal_snapshot_sequence_entries has % row(s) with real checkpoint data; refusing to drop storage', v_count;
    END IF;

    SELECT count(*) INTO v_count FROM public.global_cbl_personal_snapshot_sequence_targets;
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7596: global_cbl_personal_snapshot_sequence_targets has % row(s); refusing to drop storage', v_count;
    END IF;

    SELECT count(*) INTO v_count
    FROM public.global_cbl_migration_snapshot_entries
    WHERE is_checkpoint IS DISTINCT FROM false;
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7596: global_cbl_migration_snapshot_entries has % row(s) with real checkpoint data; refusing to drop storage', v_count;
    END IF;

    SELECT count(*) INTO v_count FROM public.global_cbl_migration_snapshot_entry_targets;
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7596: global_cbl_migration_snapshot_entry_targets has % row(s); refusing to drop storage', v_count;
    END IF;
END;
$$;

-- Target tables are unused (no code or live function reads/writes them).
DROP TABLE IF EXISTS public.cbl_replacement_state_checkpoint_targets;
DROP TABLE IF EXISTS public.global_cbl_personal_snapshot_sequence_targets;
DROP TABLE IF EXISTS public.global_cbl_migration_snapshot_entry_targets;

-- Snapshot entry is_checkpoint columns are unused (release 1 stopped
-- reading/writing them and gave them defaults).
ALTER TABLE public.cbl_replacement_state_entries
    DROP COLUMN IF EXISTS is_checkpoint;
ALTER TABLE public.global_cbl_personal_snapshot_sequence_entries
    DROP COLUMN IF EXISTS is_checkpoint;
ALTER TABLE public.global_cbl_migration_snapshot_entries
    DROP COLUMN IF EXISTS is_checkpoint;

-- Main entry checkpoint columns are unused (release 1 removed all readers,
-- writers and API fields; compat DTOs never persisted).
ALTER TABLE public.custom_cbl_entries
    DROP COLUMN IF EXISTS is_checkpoint,
    DROP COLUMN IF EXISTS checkpoint_target_issue_ids;
ALTER TABLE public.global_cbl_definition_entries
    DROP COLUMN IF EXISTS is_checkpoint,
    DROP COLUMN IF EXISTS checkpoint_target_issue_ids;
