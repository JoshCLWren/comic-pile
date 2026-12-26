-- #7656 Step 2: drop the retired undo snapshot JSON columns.
--
-- #7639 copied `snapshots.thread_states` and `snapshots.session_state` into
-- typed tables and moved every read to `snapshot_thread_states_json` and
-- `snapshot_session_state_json`. U1797961793 (#7656 step 1) stopped the
-- writers from filling the JSON columns. Both are live in production.
--
-- Before this drop, a read-only check of production on 2026-12-26 found:
--   - 992 snapshots with JSON, every one with a typed copy;
--   - the rebuilt documents equal the stored ones, except that times use
--     the `timestamptz::text` spelling of the same instant;
--   - no snapshot written in the last two days carries JSON.
--
-- The dual-write trigger reads both columns, and PostgreSQL does not drop a
-- column that a trigger names. So this file drops that trigger and its
-- function first. Nothing else changes.

SET lock_timeout = '5s';

DROP TRIGGER IF EXISTS tr_snapshots_state_tables ON public.snapshots;
DROP FUNCTION IF EXISTS public.snapshot_state_sync();

ALTER TABLE public.snapshots
    DROP COLUMN thread_states,
    DROP COLUMN session_state;

RESET lock_timeout;
