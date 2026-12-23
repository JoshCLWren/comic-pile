-- #7594: drop the two unused legacy JSON id-list columns on threads.
--
-- Production still has `threads.blocked_by_issue_ids` and
-- `threads.blocked_by_thread_ids` from the old Python app. No code reads or
-- writes them: blocked state is derived by blocked_state.rs. The baseline
-- never created them, so IF EXISTS makes this a no-op on fresh databases.

SET LOCAL lock_timeout = '5s';

ALTER TABLE public.threads DROP COLUMN IF EXISTS blocked_by_issue_ids;
ALTER TABLE public.threads DROP COLUMN IF EXISTS blocked_by_thread_ids;
