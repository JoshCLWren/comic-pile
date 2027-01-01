-- #8401: Constrain archived recommendation-context candidate-weight ids with history-preserving FKs
-- 
-- Add a history-preserving foreign key from `candidate_id` to `public.threads(id)` following the existing archive pattern:
-- preserve the archive weight row when its thread is deleted, nulling only the dead link; relax `NOT NULL` only if required.
-- 
-- Steps:
-- 1. Remove the legacy comment on candidate_id
-- 2. Drop existing foreign key constraint (if any)
-- 3. Add new foreign key with ON DELETE SET NULL
-- 4. Add leading-column index on candidate_id
-- 5. Document the change
-- 
-- This migration is idempotent and can be re-run safely.
-- 
DO $$
BEGIN
    -- Remove legacy comment
    EXECUTE $$COMMENT ON COLUMN public.reader_history_event_recommendation_context_candidate_weights.candidate_id IS NULL$$;
    
    -- Check if foreign key constraint exists and drop it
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
    
    -- Add new foreign key with ON DELETE SET NULL
    ALTER TABLE public.reader_history_event_recommendation_context_candidate_weights
    ADD CONSTRAINT reader_history_event_rec_ctx_cw_candidate_fkey
        FOREIGN KEY (candidate_id) REFERENCES public.threads(id)
        ON DELETE SET NULL;
    
    -- Add leading-column index on candidate_id
    CREATE INDEX IF NOT EXISTS ix_reader_history_event_rec_ctx_cw_candidate
        ON public.reader_history_event_recommendation_context_candidate_weights USING btree (candidate_id);
    
    RAISE NOTICE 'Added history-preserving FK on candidate_id with ON DELETE SET NULL and index';
END $$;