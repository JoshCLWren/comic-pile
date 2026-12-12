-- Release subscriptions are owned by Reading Lists, not by the retired
-- Reading Plan product. The legacy plan_id column remains as storage until the
-- storage-retirement issue removes it, but a canonical subscription does not
-- need a Plan row.
ALTER TABLE public.reading_plan_release_sources
    ALTER COLUMN plan_id DROP NOT NULL;

ALTER TABLE public.reading_plan_release_sources
    DROP CONSTRAINT IF EXISTS uq_release_source_once_per_plan_thread_volume;

CREATE UNIQUE INDEX IF NOT EXISTS uq_release_source_once_per_list_thread_volume
    ON public.reading_plan_release_sources
       (custom_cbl_list_id, thread_id, external_identity_id)
    WHERE custom_cbl_list_id IS NOT NULL;
