-- Release subscriptions are owned by Reading Lists, not by the retired
-- Reading Plan product. The legacy plan_id column remains as storage until the
-- storage-retirement issue removes it, but a canonical subscription does not
-- need a Plan row.
DO $$
BEGIN
    IF EXISTS (
        SELECT 1
        FROM information_schema.columns
        WHERE table_schema = 'public'
          AND table_name = 'reading_plan_release_sources'
          AND column_name = 'plan_id'
    ) THEN
        ALTER TABLE public.reading_plan_release_sources
            ALTER COLUMN plan_id DROP NOT NULL;
    END IF;
END $$;

ALTER TABLE public.reading_plan_release_sources
    DROP CONSTRAINT IF EXISTS uq_release_source_once_per_plan_thread_volume;

-- Migration 0003 could link two legacy Plans to the same Reading List, so one
-- list may hold several rows for the same thread and provider volume. Keep
-- every row: the list keeps the one subscription most likely to be wanted (an
-- enabled one first, then the most recently updated, then the oldest id), and
-- the rest keep their plan_id provenance with no list, the same state 0003
-- gives ambiguous records.
WITH ranked AS (
    SELECT id,
           row_number() OVER (
               PARTITION BY custom_cbl_list_id, thread_id, external_identity_id
               ORDER BY enabled DESC, updated_at DESC NULLS LAST, id
           ) AS rank
    FROM public.reading_plan_release_sources
    WHERE custom_cbl_list_id IS NOT NULL
)
UPDATE public.reading_plan_release_sources rps
SET custom_cbl_list_id = NULL
FROM ranked
WHERE rps.id = ranked.id
  AND ranked.rank > 1;

CREATE UNIQUE INDEX IF NOT EXISTS uq_release_source_once_per_list_thread_volume
    ON public.reading_plan_release_sources
       (custom_cbl_list_id, thread_id, external_identity_id)
    WHERE custom_cbl_list_id IS NOT NULL;
