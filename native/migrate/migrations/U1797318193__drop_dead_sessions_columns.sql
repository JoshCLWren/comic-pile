-- #5886 (Part-of): retire provably dead `sessions` columns. The remaining
-- `sessions` table is still live server state for Roll pending offers,
-- temporary snoozes, reading-mode and bandwidth inference (owned by the
-- #3230/#4350 remainders), so this slice drops only columns with no live
-- reader or writer:
--   * `skipped_thread_ids`, `session_mode_correction_guidance` and the five
--     `*_intent`/`intent_*` columns were only carried through
--     `row_to_json(sessions)` into the internal `ReadingSession` struct;
--     no code read or wrote them (intent inference was never implemented).
--   * `manual_die` was cleared to NULL by Reset and otherwise unused on
--     the session row; the live die ladder is event-derived
--     (`manual_die`/`reset_dice` events via dice state), never read from
--     the session row.
-- Dropping a column also drops its CHECK constraints. No durable history
-- is in these columns: events, ratings, reads and pending offers are
-- untouched.

ALTER TABLE public.sessions DROP COLUMN IF EXISTS skipped_thread_ids;
ALTER TABLE public.sessions DROP COLUMN IF EXISTS session_mode_correction_guidance;
ALTER TABLE public.sessions DROP COLUMN IF EXISTS predicted_intent;
ALTER TABLE public.sessions DROP COLUMN IF EXISTS active_intent;
ALTER TABLE public.sessions DROP COLUMN IF EXISTS intent_confidence;
ALTER TABLE public.sessions DROP COLUMN IF EXISTS intent_source;
ALTER TABLE public.sessions DROP COLUMN IF EXISTS intent_version;
ALTER TABLE public.sessions DROP COLUMN IF EXISTS manual_die;
