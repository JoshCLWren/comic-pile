-- #8400 (part of #7590, continuing the closed #7598 tracker): real foreign keys
-- for the archived typed recommendation-context table
-- reader_history_event_recommendation_contexts:
--   sc_thread_id -> public.threads(id)   selected-candidate thread
--   sc_issue_id  -> public.issues(id)    selected-candidate issue
--
-- Documented rule for existing rows: dead references (ids whose referenced
-- thread/issue row no longer exists) are nulled and counted in a NOTICE; valid
-- references are kept; no context row is ever deleted.
--
-- ON DELETE SET NULL preserves each archive row, dropping only a dead link.
-- Each FK column gets a leading index for constraint enforcement and joins.

LOCK TABLE public.reader_history_event_recommendation_contexts IN SHARE ROW EXCLUSIVE MODE;

-- Step 1: Make sc_thread_id nullable (it's currently NOT NULL) so we can use ON DELETE SET NULL
ALTER TABLE public.reader_history_event_recommendation_contexts
    ALTER COLUMN sc_thread_id DROP NOT NULL;

-- Steps 2-3 (the documented rule above): null dead references, report counts.
DO $$
DECLARE
    v_thread_count bigint;
    v_issue_count bigint;
BEGIN
    UPDATE public.reader_history_event_recommendation_contexts
       SET sc_thread_id = NULL
     WHERE sc_thread_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = reader_history_event_recommendation_contexts.sc_thread_id);

    GET DIAGNOSTICS v_thread_count = ROW_COUNT;
    RAISE NOTICE 'reader_history_event_recommendation_contexts: % orphaned sc_thread_id references nulled', v_thread_count;

    UPDATE public.reader_history_event_recommendation_contexts
       SET sc_issue_id = NULL
     WHERE sc_issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = reader_history_event_recommendation_contexts.sc_issue_id);

    GET DIAGNOSTICS v_issue_count = ROW_COUNT;
    RAISE NOTICE 'reader_history_event_recommendation_contexts: % orphaned sc_issue_id references nulled', v_issue_count;
END $$;

-- Step 4: Add foreign key constraint for sc_thread_id with ON DELETE SET NULL
ALTER TABLE public.reader_history_event_recommendation_contexts
    ADD CONSTRAINT reader_history_event_recommendation_contexts_sc_thread_id_fkey
    FOREIGN KEY (sc_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

-- Step 5: Add index for sc_thread_id FK
CREATE INDEX ix_reader_history_event_recommendation_contexts_sc_thread_id
    ON public.reader_history_event_recommendation_contexts (sc_thread_id);

-- Step 6: Add foreign key constraint for sc_issue_id with ON DELETE SET NULL
ALTER TABLE public.reader_history_event_recommendation_contexts
    ADD CONSTRAINT reader_history_event_recommendation_contexts_sc_issue_id_fkey
    FOREIGN KEY (sc_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

-- Step 7: Add index for sc_issue_id FK
CREATE INDEX ix_reader_history_event_recommendation_contexts_sc_issue_id
    ON public.reader_history_event_recommendation_contexts (sc_issue_id);

-- Step 8: Remove legacy comments
COMMENT ON COLUMN public.reader_history_event_recommendation_contexts.sc_thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_event_recommendation_contexts.sc_issue_id IS NULL;
-- The archive writer copies sc_thread_id/sc_issue_id as it finds them. While a
-- thread or issue delete cascades, the live rows still point at the deleted
-- subject. Without this the foreign keys reject the copy and the archive writer
-- skips the whole archived event. Keep each link only while its target exists.
CREATE OR REPLACE FUNCTION public.reader_history_rec_ctx_sc_link()
RETURNS trigger
LANGUAGE plpgsql
SET search_path = pg_catalog, public
AS $fn$
BEGIN
    NEW.sc_thread_id := (SELECT t.id FROM public.threads t WHERE t.id = NEW.sc_thread_id);
    NEW.sc_issue_id := (SELECT i.id FROM public.issues i WHERE i.id = NEW.sc_issue_id);
    RETURN NEW;
END
$fn$;

DROP TRIGGER IF EXISTS tr_reader_history_rec_ctx_sc_link
    ON public.reader_history_event_recommendation_contexts;
CREATE TRIGGER tr_reader_history_rec_ctx_sc_link
    BEFORE INSERT ON public.reader_history_event_recommendation_contexts
    FOR EACH ROW EXECUTE FUNCTION public.reader_history_rec_ctx_sc_link();
