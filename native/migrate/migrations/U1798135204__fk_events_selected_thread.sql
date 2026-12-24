-- #7598: a roll event's selected series is a real foreign key. Events are
-- reader history, so deleting the series keeps the event row and drops only
-- the link (SET NULL), the same way source_roll_event_id already behaves.
-- The activity read LEFT JOINs threads, so a nulled link reads as no series.
-- Never erase or reinterpret existing orphans: if any selected_thread_id
-- names no thread, stop and report the count instead of guessing.
LOCK TABLE public.events IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_threads bigint;
BEGIN
    SELECT count(*) INTO missing_threads
    FROM public.events e
    WHERE e.selected_thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = e.selected_thread_id);
    IF missing_threads <> 0 THEN
        RAISE EXCEPTION 'events orphan selected threads: % selected_thread_id; no rows changed',
            missing_threads;
    END IF;
END
$$;

ALTER TABLE public.events
    ADD CONSTRAINT events_selected_thread_id_fkey
        FOREIGN KEY (selected_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

CREATE INDEX ix_events_selected_thread_id ON public.events(selected_thread_id);
COMMENT ON COLUMN public.events.selected_thread_id IS NULL;
