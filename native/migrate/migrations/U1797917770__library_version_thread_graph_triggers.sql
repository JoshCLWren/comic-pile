-- #7634: the /threads and /reading-graph validators reuse the #7501 library
-- version. Two reader-owned tables change those answers but were not part of
-- the Roll pool's read set, so extend the same version instead of adding a
-- second one.

-- The excluded threads page carries bulk-exclusion provenance from these rows.
CREATE TRIGGER tr_queue_exclusion_groups_library_version_write
AFTER INSERT OR DELETE ON public.queue_exclusion_groups
FOR EACH ROW EXECUTE FUNCTION public.roll_pool_row_changed('user', 'user_id');

CREATE TRIGGER tr_queue_exclusion_groups_library_version_update
AFTER UPDATE ON public.queue_exclusion_groups
FOR EACH ROW WHEN (OLD::text IS DISTINCT FROM NEW::text)
EXECUTE FUNCTION public.roll_pool_row_changed('user', 'user_id');

-- The Queue row's series publication state is read from this cache table.
CREATE TRIGGER tr_series_publication_status_library_version_write
AFTER INSERT OR DELETE ON public.series_publication_status
FOR EACH ROW EXECUTE FUNCTION public.roll_pool_row_changed('thread', 'thread_id');

CREATE TRIGGER tr_series_publication_status_library_version_update
AFTER UPDATE ON public.series_publication_status
FOR EACH ROW WHEN (OLD::text IS DISTINCT FROM NEW::text)
EXECUTE FUNCTION public.roll_pool_row_changed('thread', 'thread_id');
