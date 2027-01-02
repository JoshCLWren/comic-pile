-- The schema-defaults guard fails while a `legacy:` exemption names a closed
-- issue (#7592). These markers stayed behind after their owners closed:
--   * #7602 and #7598 are closed; #7590 still owns the remaining debt.
-- Every column below is either an unread legacy JSON column that keeps its
-- R1 exemption re-pointed at #7590, or an id column that gains the real FK.
SET LOCAL lock_timeout = '5s';

-- An id the recommendation context candidate weight points at went away with
-- the candidate table, so only the position-keyed parent reference remains.
COMMENT ON COLUMN public.reader_history_event_recommendation_context_candidate_weights.candidate_id
    IS 'retired-id';

-- R1 exemptions keep an open owner: the typed storage replacement is #7590.
COMMENT ON COLUMN public.events.context IS 'legacy: #7590';
COMMENT ON COLUMN public.reader_history_events_archive.context IS 'legacy: #7590';

-- R2 + R3: these ids already resolve to a live row on every database; make the
-- reference structural instead of commented, each with a leading-column index.
-- SET NULL matches the sibling `events.undo_snapshot_id` reference.
CREATE INDEX IF NOT EXISTS ix_events_undone_by_snapshot_id
    ON public.events USING btree (undone_by_snapshot_id)
    WHERE undone_by_snapshot_id IS NOT NULL;
ALTER TABLE public.events
    ADD CONSTRAINT events_undone_by_snapshot_id_fkey
    FOREIGN KEY (undone_by_snapshot_id) REFERENCES public.snapshots(id) ON DELETE SET NULL;
COMMENT ON COLUMN public.events.undone_by_snapshot_id IS NULL;

CREATE INDEX IF NOT EXISTS ix_event_recommendation_contexts_sc_thread_id
    ON public.event_recommendation_contexts USING btree (sc_thread_id)
    WHERE sc_thread_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_event_recommendation_contexts_sc_issue_id
    ON public.event_recommendation_contexts USING btree (sc_issue_id)
    WHERE sc_issue_id IS NOT NULL;
ALTER TABLE public.event_recommendation_contexts
    ADD CONSTRAINT event_recommendation_contexts_sc_thread_id_fkey
    FOREIGN KEY (sc_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT event_recommendation_contexts_sc_issue_id_fkey
    FOREIGN KEY (sc_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;
COMMENT ON COLUMN public.event_recommendation_contexts.sc_thread_id IS 'external-id';
COMMENT ON COLUMN public.event_recommendation_contexts.sc_issue_id IS 'external-id';

CREATE INDEX IF NOT EXISTS ix_reader_history_event_rec_ctx_sc_thread_id
    ON public.reader_history_event_recommendation_contexts USING btree (sc_thread_id)
    WHERE sc_thread_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_reader_history_event_rec_ctx_sc_issue_id
    ON public.reader_history_event_recommendation_contexts USING btree (sc_issue_id)
    WHERE sc_issue_id IS NOT NULL;
ALTER TABLE public.reader_history_event_recommendation_contexts
    ADD CONSTRAINT reader_history_event_recommendation_contexts_sc_thread_id_fkey
    FOREIGN KEY (sc_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_event_recommendation_contexts_sc_issue_id_fkey
    FOREIGN KEY (sc_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;
COMMENT ON COLUMN public.reader_history_event_recommendation_contexts.sc_thread_id IS 'external-id';
COMMENT ON COLUMN public.reader_history_event_recommendation_contexts.sc_issue_id IS 'external-id';

-- R2 + R3 in one step: the archive candidate table lost the thread reference,
-- so index its leading position and constrain the thread id.
CREATE INDEX IF NOT EXISTS ix_reader_history_event_rolling_rec_ctx_candidates_thread_id
    ON public.reader_history_event_rolling_recommendation_context_candidates
    USING btree (candidate_thread_id);
ALTER TABLE public.reader_history_event_rolling_recommendation_context_candidates
    ADD CONSTRAINT reader_history_event_rolling_rec_ctx_candidates_thread_id_fkey
    FOREIGN KEY (candidate_thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;
COMMENT ON COLUMN public.reader_history_event_rolling_recommendation_context_candidates.candidate_thread_id
    IS NULL;
