-- #7598 (issue #8313): reader_history_issues id/thread_id/catalog_issue_id/
-- merged_into_issue_id/global_issue_mapping_id are real foreign keys.
-- The typed archive rows are insert-only snapshots that must survive
-- deletion of the referenced live rows, so these links use
-- ON DELETE SET NULL: the archive row is kept and only the link is
-- dropped.
-- Column semantics (mirror of the live issues row):
--   id                  -> issues(id)
--   thread_id           -> threads(id)
--   catalog_issue_id    -> catalog_issues(id)
--   merged_into_issue_id -> issues(id)
--   global_issue_mapping_id -> global_comicvine_issue_mappings(id)
-- The legacy: #7598 comments on these columns are removed.

LOCK TABLE public.reader_history_issues IN SHARE ROW EXCLUSIVE MODE;

-- Null dangling links (existing archive rows whose target rows are gone)
-- so the new foreign keys can be added without violating them. The
-- archive rows are kept; only the link is dropped.
DO $$
DECLARE
    v_issues bigint;
    v_threads bigint;
    v_catalog_issues bigint;
    v_merged bigint;
    v_global_issue_mappings bigint;
BEGIN
    PERFORM set_config('comic_pile.reader_history_maintenance', 'on', true);
    UPDATE public.reader_history_issues r
       SET id = NULL
     WHERE r.id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = r.id);
    GET DIAGNOSTICS v_issues = ROW_COUNT;
    UPDATE public.reader_history_issues r
       SET thread_id = NULL
     WHERE r.thread_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.thread_id);
    GET DIAGNOSTICS v_threads = ROW_COUNT;
    UPDATE public.reader_history_issues r
       SET catalog_issue_id = NULL
     WHERE r.catalog_issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.catalog_issues c WHERE c.id = r.catalog_issue_id);
    GET DIAGNOSTICS v_catalog_issues = ROW_COUNT;
    UPDATE public.reader_history_issues r
       SET merged_into_issue_id = NULL
     WHERE r.merged_into_issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = r.merged_into_issue_id);
    GET DIAGNOSTICS v_merged = ROW_COUNT;
    UPDATE public.reader_history_issues r
       SET global_issue_mapping_id = NULL
     WHERE r.global_issue_mapping_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.global_comicvine_issue_mappings m WHERE m.id = r.global_issue_mapping_id);
    GET DIAGNOSTICS v_global_issue_mappings = ROW_COUNT;
    PERFORM set_config('comic_pile.reader_history_maintenance', '', true);
    RAISE NOTICE 'reader_history_issues unlinked: % id, % thread_id, % catalog_issue_id, % merged_into_issue_id, % global_issue_mapping_id',
        v_issues, v_threads, v_catalog_issues, v_merged, v_global_issue_mappings;
END
$$;

CREATE OR REPLACE FUNCTION public.reader_history_archive_rows_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;
    -- purge_account deletes the journal rows; the cascade must pass here too.
    IF TG_OP = 'DELETE' AND public.account_purge_active() THEN
        RETURN OLD;
    END IF;
    -- Link columns may only move from a value to NULL, and only when every
    -- other column is unchanged. This narrow allowance is required: the
    -- ON DELETE SET NULL foreign keys on the archive id columns perform
    -- exactly such updates when a referenced live row is deleted, and the
    -- trigger cannot tell an FK-driven nullification apart from ordinary
    -- DML.
    IF TG_OP = 'UPDATE'
       AND NOT EXISTS (
            SELECT 1
            FROM jsonb_object_keys(to_jsonb(NEW)) AS k
            WHERE (to_jsonb(NEW) -> k) IS DISTINCT FROM (to_jsonb(OLD) -> k)
              AND NOT (
                   k = ANY (ARRAY[
                       'id', 'thread_id', 'user_id', 'catalog_issue_id',
                       'merged_into_issue_id', 'global_issue_mapping_id',
                       'catalog_series_id', 'global_series_mapping_id',
                       'queue_exclusion_group_id', 'next_unread_issue_id'
                   ]::name[])
                   AND (to_jsonb(OLD) -> k) IS NOT NULL
                   AND (to_jsonb(NEW) -> k) IS NULL
              )
       )
    THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION
        'reader history archive rows are insert-only; set comic_pile.reader_history_maintenance=on only for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

ALTER TABLE public.reader_history_issues
    ADD CONSTRAINT reader_history_issues_id_fkey
        FOREIGN KEY (id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_issues_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_issues_catalog_issue_id_fkey
        FOREIGN KEY (catalog_issue_id) REFERENCES public.catalog_issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_issues_merged_into_issue_id_fkey
        FOREIGN KEY (merged_into_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_issues_global_issue_mapping_id_fkey
        FOREIGN KEY (global_issue_mapping_id) REFERENCES public.global_comicvine_issue_mappings(id) ON DELETE SET NULL;

CREATE INDEX ix_reader_history_issues_id_fk
    ON public.reader_history_issues(id);
CREATE INDEX ix_reader_history_issues_thread_id_fk
    ON public.reader_history_issues(thread_id);
CREATE INDEX ix_reader_history_issues_catalog_issue_id_fk
    ON public.reader_history_issues(catalog_issue_id);
CREATE INDEX ix_reader_history_issues_merged_into_issue_id_fk
    ON public.reader_history_issues(merged_into_issue_id);
CREATE INDEX ix_reader_history_issues_global_issue_mapping_id_fk
    ON public.reader_history_issues(global_issue_mapping_id);

COMMENT ON COLUMN public.reader_history_issues.id IS NULL;
COMMENT ON COLUMN public.reader_history_issues.thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_issues.catalog_issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_issues.merged_into_issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_issues.global_issue_mapping_id IS NULL;
