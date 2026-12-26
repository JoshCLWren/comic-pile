-- #7776: Drop the `threads.manual_creator_credits` JSON column after a deploy
-- cycle on which every reader moved to `thread_manual_credits` (#7586).
--
-- Reads now come from the typed table via `thread_manual_credits_json`
-- (kept: every reader still uses it), and writers write to
-- `thread_manual_credits` directly (thread_lifecycle). The dual-write trigger
-- that mirrored the JSON column into the typed table is no longer needed, so
-- remove it, its sync functions, and finally the column itself.
--
-- ADR R10: drop the legacy JSON column once the typed table owns it.
--
-- Order matters: the trigger depends on the column (`UPDATE OF
-- manual_creator_credits`) and on the sync/trigger functions, so drop the
-- trigger first, then the functions, then the column.

DROP TRIGGER IF EXISTS tr_threads_manual_creator_credits ON public.threads;

DROP FUNCTION IF EXISTS public.threads_manual_creator_credits_trigger();
DROP FUNCTION IF EXISTS public.thread_manual_credits_sync(integer, json);

ALTER TABLE public.threads DROP COLUMN manual_creator_credits;
