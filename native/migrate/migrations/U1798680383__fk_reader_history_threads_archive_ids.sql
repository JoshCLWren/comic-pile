-- #7598 (issue #8313): reader_history_threads id/user_id/catalog_series_id/
-- global_series_mapping_id/queue_exclusion_group_id/next_unread_issue_id
-- are real foreign keys.
-- The typed archive rows are insert-only snapshots that must survive
-- deletion of the referenced live rows, so these links use
-- ON DELETE SET NULL: the archive row is kept and only the link is
-- dropped.
-- Column semantics (mirror of the live threads row):
--   id                     -> threads(id)
--   user_id                -> users(id)
--   catalog_series_id      -> catalog_series(id)
--   global_series_mapping_id -> global_comicvine_series_mappings(id)
--   queue_exclusion_group_id -> queue_exclusion_groups(id)
--   next_unread_issue_id   -> issues(id)
-- The legacy: #7598 comments on these columns are removed.

LOCK TABLE public.reader_history_threads IN SHARE ROW EXCLUSIVE MODE;

-- Null dangling links (existing archive rows whose target rows are gone)
-- so the new foreign keys can be added without violating them. The
-- archive rows are kept; only the link is dropped.
DO $$
DECLARE
    v_threads bigint;
    v_users bigint;
    v_catalog_series bigint;
    v_global_series_mappings bigint;
    v_queue_exclusion_groups bigint;
    v_issues bigint;
BEGIN
    PERFORM set_config('comic_pile.reader_history_maintenance', 'on', true);
    UPDATE public.reader_history_threads r
       SET id = NULL
     WHERE r.id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.id);
    GET DIAGNOSTICS v_threads = ROW_COUNT;
    UPDATE public.reader_history_threads r
       SET user_id = NULL
     WHERE r.user_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.users u WHERE u.id = r.user_id);
    GET DIAGNOSTICS v_users = ROW_COUNT;
    UPDATE public.reader_history_threads r
       SET catalog_series_id = NULL
     WHERE r.catalog_series_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.catalog_series c WHERE c.id = r.catalog_series_id);
    GET DIAGNOSTICS v_catalog_series = ROW_COUNT;
    UPDATE public.reader_history_threads r
       SET global_series_mapping_id = NULL
     WHERE r.global_series_mapping_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.global_comicvine_series_mappings m WHERE m.id = r.global_series_mapping_id);
    GET DIAGNOSTICS v_global_series_mappings = ROW_COUNT;
    UPDATE public.reader_history_threads r
       SET queue_exclusion_group_id = NULL
     WHERE r.queue_exclusion_group_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.queue_exclusion_groups g WHERE g.id = r.queue_exclusion_group_id);
    GET DIAGNOSTICS v_queue_exclusion_groups = ROW_COUNT;
    UPDATE public.reader_history_threads r
       SET next_unread_issue_id = NULL
     WHERE r.next_unread_issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = r.next_unread_issue_id);
    GET DIAGNOSTICS v_issues = ROW_COUNT;
    PERFORM set_config('comic_pile.reader_history_maintenance', '', true);
    RAISE NOTICE 'reader_history_threads unlinked: % id, % user_id, % catalog_series_id, % global_series_mapping_id, % queue_exclusion_group_id, % next_unread_issue_id',
        v_threads, v_users, v_catalog_series, v_global_series_mappings, v_queue_exclusion_groups, v_issues;
END
$$;

ALTER TABLE public.reader_history_threads
    ADD CONSTRAINT reader_history_threads_id_fkey
        FOREIGN KEY (id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_threads_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_threads_catalog_series_id_fkey
        FOREIGN KEY (catalog_series_id) REFERENCES public.catalog_series(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_threads_global_series_mapping_id_fkey
        FOREIGN KEY (global_series_mapping_id) REFERENCES public.global_comicvine_series_mappings(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_threads_queue_exclusion_group_id_fkey
        FOREIGN KEY (queue_exclusion_group_id) REFERENCES public.queue_exclusion_groups(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_threads_next_unread_issue_id_fkey
        FOREIGN KEY (next_unread_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

CREATE INDEX ix_reader_history_threads_id_fk
    ON public.reader_history_threads(id);
CREATE INDEX ix_reader_history_threads_user_id_fk
    ON public.reader_history_threads(user_id);
CREATE INDEX ix_reader_history_threads_catalog_series_id_fk
    ON public.reader_history_threads(catalog_series_id);
CREATE INDEX ix_reader_history_threads_global_series_mapping_id_fk
    ON public.reader_history_threads(global_series_mapping_id);
CREATE INDEX ix_reader_history_threads_queue_exclusion_group_id_fk
    ON public.reader_history_threads(queue_exclusion_group_id);
CREATE INDEX ix_reader_history_threads_next_unread_issue_id_fk
    ON public.reader_history_threads(next_unread_issue_id);

COMMENT ON COLUMN public.reader_history_threads.id IS NULL;
COMMENT ON COLUMN public.reader_history_threads.user_id IS NULL;
COMMENT ON COLUMN public.reader_history_threads.catalog_series_id IS NULL;
COMMENT ON COLUMN public.reader_history_threads.global_series_mapping_id IS NULL;
COMMENT ON COLUMN public.reader_history_threads.queue_exclusion_group_id IS NULL;
COMMENT ON COLUMN public.reader_history_threads.next_unread_issue_id IS NULL;
