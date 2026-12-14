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

-- Live delta evidence requires the explicit delta identity: classification
-- metadata `snapshot_kind = 'delta'` stamped with `schema_version = 2` by a
-- per-action writer. A payload that merely claims `_version = 2` (or a lone
-- `schema_version = 2` on a session-start/legacy-full row) is NOT live
-- evidence: payload fields alone must never resurrect full-restore semantics.
UPDATE public.snapshots
SET expires_at = created_at + interval '90 days'
WHERE snapshot_kind = 'delta'
  AND schema_version = 2;

-- Every other row (session-start, legacy-full, unknown, unclassified, a
-- v2-shaped payload without the explicit delta identity, or a delta row
-- naming no event to correct) is no longer a restore point. Expiring it at
-- creation is non-destructive: the row remains until #5886 drops the column,
-- but no reader may apply it any more.
UPDATE public.snapshots
SET expires_at = created_at
WHERE snapshot_kind IS DISTINCT FROM 'delta'
   OR schema_version IS DISTINCT FROM 2
   OR event_id IS NULL;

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

-- Expiry is structural, not optional: every backfilled row above carries an
-- expires_at, and writers stamp one explicitly. A missing expiry can never
-- again be read as "live forever"; readers additionally treat NULL as
-- expired so an unmigrated row fails closed.
ALTER TABLE public.snapshots ALTER COLUMN expires_at SET NOT NULL;
ALTER TABLE public.issue_read_operations ALTER COLUMN expires_at SET NOT NULL;
ALTER TABLE public.issue_duplicate_reconciliations ALTER COLUMN expires_at SET NOT NULL;
