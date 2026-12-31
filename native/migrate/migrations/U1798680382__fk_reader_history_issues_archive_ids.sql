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
       AND (
           (TG_TABLE_NAME = 'reader_history_issues'
               AND NEW.history_record_id IS NOT DISTINCT FROM OLD.history_record_id
               AND NEW.reason IS NOT DISTINCT FROM OLD.reason
               AND NEW.archived_at IS NOT DISTINCT FROM OLD.archived_at
               AND NEW.issue_number IS NOT DISTINCT FROM OLD.issue_number
               AND NEW.status IS NOT DISTINCT FROM OLD.status
               AND NEW.read_at IS NOT DISTINCT FROM OLD.read_at
               AND NEW.created_at IS NOT DISTINCT FROM OLD.created_at
               AND NEW."position" IS NOT DISTINCT FROM OLD."position"
               AND NEW.merged_at IS NOT DISTINCT FROM OLD.merged_at
               AND NEW.issue_number_alias IS NOT DISTINCT FROM OLD.issue_number_alias
               AND NEW.on_sale_date IS NOT DISTINCT FROM OLD.on_sale_date
               AND (NEW.id IS NOT DISTINCT FROM OLD.id OR (OLD.id IS NOT NULL AND NEW.id IS NULL))
               AND (NEW.thread_id IS NOT DISTINCT FROM OLD.thread_id OR (OLD.thread_id IS NOT NULL AND NEW.thread_id IS NULL))
               AND (NEW.catalog_issue_id IS NOT DISTINCT FROM OLD.catalog_issue_id OR (OLD.catalog_issue_id IS NOT NULL AND NEW.catalog_issue_id IS NULL))
               AND (NEW.merged_into_issue_id IS NOT DISTINCT FROM OLD.merged_into_issue_id OR (OLD.merged_into_issue_id IS NOT NULL AND NEW.merged_into_issue_id IS NULL))
               AND (NEW.global_issue_mapping_id IS NOT DISTINCT FROM OLD.global_issue_mapping_id OR (OLD.global_issue_mapping_id IS NOT NULL AND NEW.global_issue_mapping_id IS NULL))
           )
        OR (TG_TABLE_NAME = 'reader_history_threads'
               AND NEW.history_record_id IS NOT DISTINCT FROM OLD.history_record_id
               AND NEW.reason IS NOT DISTINCT FROM OLD.reason
               AND NEW.archived_at IS NOT DISTINCT FROM OLD.archived_at
               AND NEW.title IS NOT DISTINCT FROM OLD.title
               AND NEW.format IS NOT DISTINCT FROM OLD.format
               AND NEW.status IS NOT DISTINCT FROM OLD.status
               AND NEW.queue_position IS NOT DISTINCT FROM OLD.queue_position
               AND NEW.queue_position_is_manual IS NOT DISTINCT FROM OLD.queue_position_is_manual
               AND NEW.queue_order_key IS NOT DISTINCT FROM OLD.queue_order_key
               AND NEW.is_blocked IS NOT DISTINCT FROM OLD.is_blocked
               AND NEW.issues_remaining IS NOT DISTINCT FROM OLD.issues_remaining
               AND NEW.publishing_run_complete IS NOT DISTINCT FROM OLD.publishing_run_complete
               AND NEW.notes IS NOT DISTINCT FROM OLD.notes
               AND NEW.is_test IS NOT DISTINCT FROM OLD.is_test
               AND NEW.last_rating IS NOT DISTINCT FROM OLD.last_rating
               AND NEW.last_activity_at IS NOT DISTINCT FROM OLD.last_activity_at
               AND NEW.created_at IS NOT DISTINCT FROM OLD.created_at
               AND NEW.total_issues IS NOT DISTINCT FROM OLD.total_issues
               AND NEW.reading_progress IS NOT DISTINCT FROM OLD.reading_progress
               AND (NEW.id IS NOT DISTINCT FROM OLD.id OR (OLD.id IS NOT NULL AND NEW.id IS NULL))
               AND (NEW.user_id IS NOT DISTINCT FROM OLD.user_id OR (OLD.user_id IS NOT NULL AND NEW.user_id IS NULL))
               AND (NEW.catalog_series_id IS NOT DISTINCT FROM OLD.catalog_series_id OR (OLD.catalog_series_id IS NOT NULL AND NEW.catalog_series_id IS NULL))
               AND (NEW.global_series_mapping_id IS NOT DISTINCT FROM OLD.global_series_mapping_id OR (OLD.global_series_mapping_id IS NOT NULL AND NEW.global_series_mapping_id IS NULL))
               AND (NEW.queue_exclusion_group_id IS NOT DISTINCT FROM OLD.queue_exclusion_group_id OR (OLD.queue_exclusion_group_id IS NOT NULL AND NEW.queue_exclusion_group_id IS NULL))
               AND (NEW.next_unread_issue_id IS NOT DISTINCT FROM OLD.next_unread_issue_id OR (OLD.next_unread_issue_id IS NOT NULL AND NEW.next_unread_issue_id IS NULL))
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
