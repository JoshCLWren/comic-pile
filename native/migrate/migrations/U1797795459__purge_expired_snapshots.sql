-- #7588 (Part of #7575): purge dead undo evidence and stop it accumulating.
--
-- Measured on production 2026-12-20: `snapshots` was 193 MB of a 505 MB
-- database and 18,679 of its 19,669 rows were already expired
-- (`expires_at < now()`), about 155 MB:
--
--   kind           rows    expired   JSON size
--   session_start  16,465  16,465    108 MB
--   legacy_full     1,613   1,613     45 MB
--   delta           1,591     601    2.5 MB
--
-- Undo reads only live delta evidence: `undo_apply.rs` SNAPSHOT_SQL and
-- LATEST_DELTA_SQL both require `snapshot_kind = 'delta' AND schema_version = 2
-- AND event_id IS NOT NULL AND expires_at > NOW()`. Nothing writes
-- `session_start`/`legacy_full` any more, and nothing but test fixtures even
-- names them: `grep -rn "session_start\|legacy_full" native/` finds only
-- U1797230178's comment, a comment in reading_session.rs, one test seed in
-- roll_migrated_routes_http.rs, and the unrelated `ix_session_started_at`
-- index name on `sessions`. U1797230178 already expired every non-delta
-- row at creation, so those kinds are unconditionally dead as well.
--
-- Irreversible by design: every deleted row is either expired or a retired
-- kind no reader may apply. Expiry is structural (U1797230178 made
-- `expires_at` NOT NULL and readers fail closed), so no deleted row can become
-- readable again; there is no down migration and restoring one would
-- resurrect a restore point the undo contract already forbids.
--
-- Lock safety: a DELETE takes only RowExclusiveLock, which never blocks the
-- undo reader or another writer. The real cost is one long statement over
-- ~155 MB of TOAST'd payloads, so the delete runs in 1,000-row batches. The
-- batch cursor advances past the last deleted id through the primary-key
-- index, so total work stays linear in table size instead of rescanning the
-- same pages per batch. Refinery still runs the whole migration and its
-- history insert in one transaction: a failure rolls every batch back, and a
-- re-run does nothing because the version is recorded (the DELETE itself is
-- also idempotent).

DO $$
DECLARE
    purged integer;
    last_id integer := 0;
BEGIN
    LOOP
        WITH doomed AS (
            SELECT id
            FROM public.snapshots
            WHERE id > last_id
              AND (
                  expires_at < now()
                  OR snapshot_kind IN ('session_start', 'legacy_full')
              )
            ORDER BY id
            LIMIT 1000
        ), deleted AS (
            DELETE FROM public.snapshots AS snapshot
            USING doomed
            WHERE snapshot.id = doomed.id
            RETURNING snapshot.id
        )
        SELECT count(*), max(id) INTO purged, last_id FROM deleted;

        EXIT WHEN purged = 0;
    END LOOP;
END
$$;
