-- #7776 Drop the legacy manual creator credits JSON column.
--
-- Step 2 of 2: #7586 moved reads to `thread_manual_credits` and writers to
-- the typed table. This migration removes the dual-write trigger and sync
-- functions, then drops `threads.manual_creator_credits` (ADR R10).
--
-- Safety: abort if any thread has a non-empty legacy JSON value but no typed
-- rows, which would mean the typed table is missing data.

SET lock_timeout = '5s';
SET statement_timeout = '30s';

DO $$
DECLARE
    missing_count integer;
BEGIN
    SELECT count(*) INTO missing_count
    FROM public.threads t
    WHERE jsonb_typeof(t.manual_creator_credits::jsonb) = 'array'
      AND jsonb_array_length(t.manual_creator_credits::jsonb) > 0
      AND NOT EXISTS (
          SELECT 1
          FROM public.thread_manual_credits mc
          WHERE mc.thread_id = t.id
      );
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'drop_threads_manual_creator_credits: % thread(s) have legacy manual_creator_credits but no typed rows',
            missing_count;
    END IF;
END
$$;

DROP TRIGGER IF EXISTS tr_threads_manual_creator_credits ON public.threads;
DROP FUNCTION IF EXISTS public.threads_manual_creator_credits_trigger();
DROP FUNCTION IF EXISTS public.thread_manual_credits_sync(integer, json);
DROP FUNCTION IF EXISTS public.thread_manual_credits_parse(json);

ALTER TABLE public.threads DROP COLUMN IF EXISTS manual_creator_credits;
