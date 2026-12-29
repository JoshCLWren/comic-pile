-- #7597: replace the polymorphic queue_exclusion_groups.source_id with a real
-- link. Only reading lists name a row that still exists as a thing; the app
-- never removes by reading plan or crossover, so those keep only the name.
-- Ids of lists that were already deleted are dropped with the column.
ALTER TABLE public.queue_exclusion_groups
    ADD COLUMN reading_list_id integer
        REFERENCES public.custom_cbl_lists (id) ON DELETE SET NULL;

CREATE INDEX ix_queue_exclusion_groups_reading_list_id
    ON public.queue_exclusion_groups (reading_list_id);

UPDATE public.queue_exclusion_groups AS g
SET reading_list_id = l.id
FROM public.custom_cbl_lists AS l
WHERE g.source_kind = 'reading_list' AND l.id = g.source_id AND l.user_id = g.user_id;

ALTER TABLE public.queue_exclusion_groups DROP COLUMN source_id;
