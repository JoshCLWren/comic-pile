-- #8402 (part of #7590, continuing the closed #7598 tracker): a history-preserving
-- foreign key for the archived rolling-recommendation candidates:
--   candidate_thread_id -> public.threads(id)
--
-- Documented rule for existing rows: a dead link (an id with no thread row) is
-- nulled and counted in a NOTICE; a valid link is kept; no archive row is ever
-- deleted. Every statement here can run again without change.

LOCK TABLE public.reader_history_event_rolling_recommendation_context_candidates
    IN SHARE ROW EXCLUSIVE MODE;

-- ON DELETE SET NULL and the cleanup below both write NULL into this column.
ALTER TABLE public.reader_history_event_rolling_recommendation_context_candidates
    ALTER COLUMN candidate_thread_id DROP NOT NULL;

DO $$
DECLARE
    v_dead bigint;
BEGIN
    UPDATE public.reader_history_event_rolling_recommendation_context_candidates c
       SET candidate_thread_id = NULL
     WHERE c.candidate_thread_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = c.candidate_thread_id);
    GET DIAGNOSTICS v_dead = ROW_COUNT;
    RAISE NOTICE 'reader_history_event_rolling_recommendation_context_candidates: % dead candidate_thread_id links nulled', v_dead;
END $$;

ALTER TABLE public.reader_history_event_rolling_recommendation_context_candidates
    DROP CONSTRAINT IF EXISTS reader_history_event_rolling_rec_ctx_candidates_thread_fkey;
ALTER TABLE public.reader_history_event_rolling_recommendation_context_candidates
    ADD CONSTRAINT reader_history_event_rolling_rec_ctx_candidates_thread_fkey
    FOREIGN KEY (candidate_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS ix_reader_history_event_rolling_rec_ctx_candidates_thread
    ON public.reader_history_event_rolling_recommendation_context_candidates
    USING btree (candidate_thread_id);

COMMENT ON COLUMN public.reader_history_event_rolling_recommendation_context_candidates.candidate_thread_id
    IS NULL;

-- The archive writer copies candidate ids as it finds them. While a thread delete
-- cascades, a live row can still point at the thread that is going away. Without
-- this the new key rejects the copy.
CREATE OR REPLACE FUNCTION public.reader_history_rolling_rec_ctx_candidate_link()
RETURNS trigger
LANGUAGE plpgsql
SET search_path = pg_catalog, public
AS $fn$
BEGIN
    NEW.candidate_thread_id :=
        (SELECT t.id FROM public.threads t WHERE t.id = NEW.candidate_thread_id);
    RETURN NEW;
END
$fn$;

DROP TRIGGER IF EXISTS tr_reader_history_rolling_rec_ctx_candidate_link
    ON public.reader_history_event_rolling_recommendation_context_candidates;
CREATE TRIGGER tr_reader_history_rolling_rec_ctx_candidate_link
    BEFORE INSERT ON public.reader_history_event_rolling_recommendation_context_candidates
    FOR EACH ROW EXECUTE FUNCTION public.reader_history_rolling_rec_ctx_candidate_link();
