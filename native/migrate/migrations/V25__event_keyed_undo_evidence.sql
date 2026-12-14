-- #3230: per-action undo evidence is keyed by user/event/operation identity,
-- not by reading session. Session-keyed full snapshots (session_start and
-- legacy full restores) are retired: their rows stay as inert history with an
-- already-passed expiry, so nothing is replayed and nothing is erased.
-- Individual delta evidence (one rating/edit) lives for 90 days from creation,
-- retroactive; expiration is evaluated at read/undo time, with no archive or
-- background job. The same 90-day bound applies to bulk read operations and
-- duplicate-reconciliation undo evidence. Permanent history (events, notes,
-- ratings, issue progress) is untouched: these rows are only undo evidence.
-- #5886 owns the final removal of the session-only routes, clients and the
-- now-unreferenced session_id column.

ALTER TABLE public.snapshots
    ADD COLUMN IF NOT EXISTS user_id integer REFERENCES public.users(id) ON DELETE CASCADE,
    ADD COLUMN IF NOT EXISTS expires_at timestamp with time zone DEFAULT (now() + interval '90 days');

-- Migrate the durable owner reference off the session row before any writer
-- stops stamping session_id: every legacy snapshot keeps its exact owner.
UPDATE public.snapshots s
SET user_id = sess.user_id
FROM public.sessions sess
WHERE sess.id = s.session_id AND s.user_id IS NULL;

-- Delta evidence (version-two per-action payloads) expires 90 days after
-- creation, retroactive to rows written before this migration.
UPDATE public.snapshots
SET expires_at = created_at + interval '90 days'
WHERE snapshot_kind = 'delta'
   OR schema_version = 2
   OR (thread_states ->> '_version') = '2';

-- Session-start/full snapshots are no longer restore points. Expiring them at
-- creation is non-destructive: the row remains until #5886 drops the column,
-- but no reader may apply it any more.
UPDATE public.snapshots
SET expires_at = created_at
WHERE snapshot_kind IS DISTINCT FROM 'delta'
  AND schema_version IS DISTINCT FROM 2
  AND (thread_states ->> '_version') IS DISTINCT FROM '2';

-- Evidence is no longer owned by a session lifecycle: the column becomes
-- nullable legacy linkage and deleting a session can no longer cascade-delete
-- undo evidence owed to a user/event.
ALTER TABLE public.snapshots ALTER COLUMN session_id DROP NOT NULL;
ALTER TABLE public.snapshots DROP CONSTRAINT IF EXISTS snapshots_session_id_fkey;
ALTER TABLE public.snapshots
    ADD CONSTRAINT snapshots_session_id_fkey
    FOREIGN KEY (session_id) REFERENCES public.sessions(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS ix_snapshots_user_expiry
    ON public.snapshots (user_id, expires_at, created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS ix_snapshots_event_id
    ON public.snapshots (event_id) WHERE event_id IS NOT NULL;

ALTER TABLE public.issue_read_operations
    ADD COLUMN IF NOT EXISTS expires_at timestamp with time zone DEFAULT (now() + interval '90 days');
UPDATE public.issue_read_operations
SET expires_at = created_at + interval '90 days';

ALTER TABLE public.issue_duplicate_reconciliations
    ADD COLUMN IF NOT EXISTS expires_at timestamp with time zone DEFAULT (now() + interval '90 days');
UPDATE public.issue_duplicate_reconciliations
SET expires_at = applied_at + interval '90 days';

CREATE INDEX IF NOT EXISTS ix_issue_read_operations_user_expiry
    ON public.issue_read_operations (user_id, expires_at, created_at DESC);
CREATE INDEX IF NOT EXISTS ix_issue_duplicate_reconciliations_user_expiry
    ON public.issue_duplicate_reconciliations (user_id, expires_at, applied_at DESC);
