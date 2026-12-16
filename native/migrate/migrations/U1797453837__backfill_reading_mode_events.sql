-- #3230: migrate the session-scoped reading-mode fallback onto durable
-- event identity.
--
-- Since #7218 no writer updates the legacy `sessions` reading-mode columns,
-- and since #4350 the `reading_mode` event is the only durable record of a
-- mode transition. The last session dependency was a read-only fallback:
-- when a user had no `reading_mode` event at all, the mode reader consulted
-- the user's winning live session row (unended, six-hour activity window,
-- pending priority, then recency/started_at/id tie-break). This migration
-- converts that fallback into durable state so the runtime fallback can be
-- removed and the `sessions` table stays inert until #5886 drops it.
--
-- For every user whose exact winning live legacy row carries mode state and
-- who has no `reading_mode` event at all, append one `reading_mode` event
-- carrying the row's exact {bandwidth, intent, source, suggested} values.
-- The event is never stamped with a session id; historical events are
-- neither replayed nor erased, and no `sessions` row is modified or removed.
--
-- Parity and safety:
-- - The winning row uses the same owner scoping, six-hour activity cutoff,
--   pending priority and tie-break order as the retired runtime resolver
--   (`reading_session::SESSION_RESOLUTION_BODY` under the default 6-hour
--   policy), evaluated at migration time.
-- - Each owner is advisory-locked (the same key the mode writers hold) and
--   the absence of any `reading_mode` event is rechecked immediately before
--   the insert, so a newer or concurrent mode event is never overwritten or
--   duplicated.
-- - A winning row whose mode state is entirely empty (all columns NULL,
--   suggested false) is not backfilled: durable empty state adds nothing,
--   and the event-sourced reader returns the same empty state it would have
--   returned from the row. The filter applies to the winner only — an
--   empty-mode pending winner means empty state even when another live row
--   carries mode state, exactly as the retired resolver behaved.
-- - Idempotent: re-running adds nothing (the per-owner NOT EXISTS guard).
--
-- Persistence policy (owner directive 2026-12-16): converting the previously
-- session-scoped fallback to durable state intentionally outlives the
-- session window. A backfilled mode stays effective for as long as any event
-- does and is superseded only by a newer `reading_mode` event.
DO $$
DECLARE
  rec RECORD;
BEGIN
  FOR rec IN
    WITH live AS (
      SELECT s.id,
             s.user_id,
             s.started_at,
             s.pending_thread_id,
             s.pending_issue_id,
             s.reading_bandwidth,
             s.reading_intent,
             s.reading_mode_source,
             s.reading_mode_suggested,
             greatest(
               s.started_at,
               CASE
                 WHEN s.pending_thread_id IS NOT NULL OR s.pending_issue_id IS NOT NULL
                 THEN s.pending_thread_updated_at
               END,
               e.last_event
             ) AS last_activity
      FROM public.sessions s
      LEFT JOIN LATERAL (
        SELECT max(timestamp) AS last_event
        FROM public.events
        WHERE session_id = s.id
      ) e ON true
      WHERE s.ended_at IS NULL
    ),
    ranked AS (
      SELECT live.*,
             row_number() OVER (
               PARTITION BY live.user_id
               ORDER BY (live.pending_thread_id IS NOT NULL OR live.pending_issue_id IS NOT NULL) DESC,
                        live.last_activity DESC,
                        live.started_at DESC,
                        live.id DESC
             ) AS winning
      FROM live
      WHERE live.last_activity >= now() - make_interval(hours => 6)
    )
    -- The mode-state filter applies to the winning row only, after ranking:
    -- the retired resolver ranked every live row in the window and then
    -- read the winner's columns, so an empty-mode winning row means empty
    -- state even when another live row carries mode state.
    SELECT id, user_id, reading_bandwidth, reading_intent,
           reading_mode_source, reading_mode_suggested
    FROM ranked
    WHERE winning = 1
      AND (
            reading_bandwidth IS NOT NULL
         OR reading_intent IS NOT NULL
         OR reading_mode_source IS NOT NULL
         OR reading_mode_suggested
      )
  LOOP
    -- Lock the owner (the same advisory key the mode writers hold), then
    -- recheck for a superseding event before backfilling.
    PERFORM pg_advisory_xact_lock(rec.user_id::bigint);
    IF NOT EXISTS (
      SELECT 1 FROM public.events
      WHERE user_id = rec.user_id AND type = 'reading_mode'
    ) THEN
      INSERT INTO public.events (type, user_id, context, timestamp)
      VALUES (
        'reading_mode',
        rec.user_id,
        -- json_build_object yields json directly; the ::text form is only
        -- for bound driver parameters, which PostgreSQL will not implicitly
        -- cast into the json column.
        json_build_object(
          'bandwidth', rec.reading_bandwidth,
          'intent', rec.reading_intent,
          'source', rec.reading_mode_source,
          'suggested', rec.reading_mode_suggested
        ),
        NOW()
      );
    END IF;
  END LOOP;
END
$$;
