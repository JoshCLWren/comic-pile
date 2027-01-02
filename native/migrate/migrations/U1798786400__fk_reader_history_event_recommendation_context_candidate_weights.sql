-- #8401: Constrain archived recommendation-context candidate-weight ids with history-preserving FKs
--
-- Add a history-preserving foreign key from `candidate_id` to `public.threads(id)`
-- following the existing archive pattern: preserve the archive weight row when its
-- thread is deleted, nulling only the dead link. Relax `NOT NULL` on `candidate_id`
-- so ON DELETE SET NULL can actually clear dead links.

-- Steps:
-- 1. Relax `NOT NULL` on candidate_id so the cleanup and SET NULL can clear
--    dead links.
-- 2. Null existing archive rows whose `candidate_id` points at a deleted thread,
--    documenting how many were nulled.
-- 3. Remove the legacy comment on candidate_id.
-- 4. Drop any existing foreign key constraint (if any).
-- 5. Add new foreign key with ON DELETE SET NULL.
-- 6. Add leading-column index on candidate_id.
-- 7. Document the change.

-- This migration is idempotent and can be re-run safely.

DO $$
DECLARE
    v_dead_candidate bigint;
BEGIN
    -- 1. Relax NOT NULL first: the cleanup below writes NULL into this column.
    ALTER TABLE public.reader_history_event_recommendation_context_candidate_weights
        ALTER COLUMN candidate_id DROP NOT NULL;

    -- 2. Null dangling links: archive rows whose referenced thread no longer exists.
    --    The archive weight row is kept; only the dead link is dropped.
    UPDATE public.reader_history_event_recommendation_context_candidate_weights cw
       SET candidate_id = NULL
     WHERE cw.candidate_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = cw.candidate_id);
    GET DIAGNOSTICS v_dead_candidate = ROW_COUNT;

    -- 3. Remove legacy comment on candidate_id. Do not write the dollar-quote
    --    tag of this block in a comment: it ends the block early.
    EXECUTE 'COMMENT ON COLUMN public.reader_history_event_recommendation_context_candidate_weights.candidate_id IS NULL';

    -- 4. Drop existing foreign key constraint (if any).
    IF EXISTS (
        SELECT 1
        FROM information_schema.table_constraints tc
        JOIN information_schema.key_column_usage kcu
          ON tc.constraint_name = kcu.constraint_name
         AND tc.table_name = kcu.table_name
        WHERE tc.constraint_type = 'FOREIGN KEY'
          AND tc.table_name = 'reader_history_event_recommendation_context_candidate_weights'
          AND kcu.column_name = 'candidate_id'
    ) THEN
        ALTER TABLE public.reader_history_event_recommendation_context_candidate_weights
        DROP CONSTRAINT reader_history_event_rec_ctx_cw_candidate_fkey;
    END IF;

    -- 5. Add new foreign key with ON DELETE SET NULL.
    ALTER TABLE public.reader_history_event_recommendation_context_candidate_weights
    ADD CONSTRAINT reader_history_event_rec_ctx_cw_candidate_fkey
        FOREIGN KEY (candidate_id) REFERENCES public.threads(id)
        ON DELETE SET NULL;

    -- 6. Add leading-column index on candidate_id.
    CREATE INDEX IF NOT EXISTS ix_reader_history_event_rec_ctx_cw_candidate
        ON public.reader_history_event_recommendation_context_candidate_weights USING btree (candidate_id);

    RAISE NOTICE 'reader_history_event_recommendation_context_candidate_weights: nulled % dead candidate_id links; added ON DELETE SET NULL FK and leading index',
        v_dead_candidate;
END $$;

-- The archive writer copies candidate_id as it finds it. While a thread delete
-- cascades, the live rows still point at the deleted thread. Without this the
-- new key rejects the copy and the writer skips the whole archived event.
CREATE OR REPLACE FUNCTION public.reader_history_rec_ctx_weight_link()
RETURNS trigger
LANGUAGE plpgsql
SET search_path = pg_catalog, public
AS $fn$
BEGIN
    NEW.candidate_id := (SELECT t.id FROM public.threads t WHERE t.id = NEW.candidate_id);
    RETURN NEW;
END
$fn$;

DROP TRIGGER IF EXISTS tr_reader_history_rec_ctx_weight_link
    ON public.reader_history_event_recommendation_context_candidate_weights;
CREATE TRIGGER tr_reader_history_rec_ctx_weight_link
    BEFORE INSERT ON public.reader_history_event_recommendation_context_candidate_weights
    FOR EACH ROW EXECUTE FUNCTION public.reader_history_rec_ctx_weight_link();
