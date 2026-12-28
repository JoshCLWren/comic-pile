-- #7899: roll_tag_filter_tags is the canonical store. Drop the legacy
-- dual-write trigger/function and the array columns. Historical migrations
-- remain unchanged.
DROP TRIGGER IF EXISTS sync_roll_tag_filter_tags ON public.roll_tag_filters;
DROP FUNCTION IF EXISTS public.sync_roll_tag_filter_tags();

ALTER TABLE public.roll_tag_filters
    DROP COLUMN IF EXISTS include_tag_ids,
    DROP COLUMN IF EXISTS exclude_tag_ids;
