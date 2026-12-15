-- #3230: per-action undo evidence is keyed by user/event/operation identity,
-- never by a reading session. U1797230178 migrated the owner reference off
-- the session row (`snapshots.user_id` backfilled from the session owner),
-- made `session_id` nullable legacy linkage, and every writer stopped
-- stamping it. The session-keyed restore route that still read the column
-- is now deleted, so the linkage is unreferenced: drop the column (and its
-- FK with it). Rows, expiry and delta identity are untouched; permanent
-- history (events, notes, ratings, issue progress) is not in this table.

ALTER TABLE public.snapshots DROP COLUMN IF EXISTS session_id;
