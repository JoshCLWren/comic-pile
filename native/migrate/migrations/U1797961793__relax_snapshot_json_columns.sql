-- #7656 Step 1: let writers stop storing the snapshots JSON documents.
--
-- Deploy order: migrations run before the new code. The live code still
-- inserts `thread_states` and `session_state`, so the dual-write trigger must
-- keep copying them. The new code omits both columns and calls
-- `snapshot_state_copy` itself, so the trigger must skip an insert that has
-- neither: a second copy would collide on `snapshot_sessions`.
--
-- Nothing is dropped and no row changes here. The column drop is a separate
-- pull request after this is confirmed live (owner rule on #7656).

SET lock_timeout = '5s';

-- New writers store nothing in the JSON columns.
ALTER TABLE public.snapshots ALTER COLUMN thread_states DROP NOT NULL;

-- Copy only when a JSON document is present. An old-style insert keeps the
-- dual write; a new-style insert copies once, from the writer.
DROP TRIGGER IF EXISTS tr_snapshots_state_tables ON public.snapshots;
CREATE TRIGGER tr_snapshots_state_tables
AFTER INSERT OR UPDATE OF thread_states, session_state ON public.snapshots
FOR EACH ROW
WHEN (NEW.thread_states IS NOT NULL OR NEW.session_state IS NOT NULL)
EXECUTE FUNCTION public.snapshot_state_sync();

RESET lock_timeout;
