-- #7598 (issue #8314): reader_history_metadata_corrections and
-- reader_history_read_operation_items archive id columns are real foreign keys.
-- These typed archive rows are insert-only snapshots that must survive deletion
-- of the referenced live rows, so every link uses ON DELETE SET NULL: the
-- archive row is kept and only the link is dropped.
-- Column semantics (mirror of the live rows):
--   reader_history_metadata_corrections.id        -> issue_metadata_corrections(id)
--   reader_history_metadata_corrections.issue_id  -> issues(id)
--   reader_history_metadata_corrections.created_by -> users(id)
--   reader_history_read_operation_items.id         -> issue_read_operation_items(id)
--   reader_history_read_operation_items.operation_id -> issue_read_operations(id)
--   reader_history_read_operation_items.issue_id   -> issues(id)
--   reader_history_read_operation_items.thread_id  -> threads(id)
-- The legacy: #7598 comments on these columns are removed.
-- The typed archive writer in U1798746331__fk_reader_history_mappings_archive_ids.sql
-- already guards these branches against dangling snapshot links.

LOCK TABLE public.reader_history_metadata_corrections IN SHARE ROW EXCLUSIVE MODE;
LOCK TABLE public.reader_history_read_operation_items IN SHARE ROW EXCLUSIVE MODE;

-- Null dangling links in existing archive rows so the new foreign keys can be
-- added without violating them. No archive row is deleted.

DO $$
DECLARE
    v_corrections_id bigint;
    v_corrections_issue_id bigint;
    v_corrections_created_by bigint;
    v_read_items_id bigint;
    v_read_items_operation_id bigint;
    v_read_items_issue_id bigint;
    v_read_items_thread_id bigint;
BEGIN
    PERFORM set_config('comic_pile.reader_history_maintenance', 'on', true);
    UPDATE public.reader_history_metadata_corrections r
       SET id = NULL
     WHERE r.id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issue_metadata_corrections t WHERE t.id = r.id);
    GET DIAGNOSTICS v_corrections_id = ROW_COUNT;
    UPDATE public.reader_history_metadata_corrections r
       SET issue_id = NULL
     WHERE r.issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues t WHERE t.id = r.issue_id);
    GET DIAGNOSTICS v_corrections_issue_id = ROW_COUNT;
    UPDATE public.reader_history_metadata_corrections r
       SET created_by = NULL
     WHERE r.created_by IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.users t WHERE t.id = r.created_by);
    GET DIAGNOSTICS v_corrections_created_by = ROW_COUNT;
    UPDATE public.reader_history_read_operation_items r
       SET id = NULL
     WHERE r.id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issue_read_operation_items t WHERE t.id = r.id);
    GET DIAGNOSTICS v_read_items_id = ROW_COUNT;
    UPDATE public.reader_history_read_operation_items r
       SET operation_id = NULL
     WHERE r.operation_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issue_read_operations t WHERE t.id = r.operation_id);
    GET DIAGNOSTICS v_read_items_operation_id = ROW_COUNT;
    UPDATE public.reader_history_read_operation_items r
       SET issue_id = NULL
     WHERE r.issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues t WHERE t.id = r.issue_id);
    GET DIAGNOSTICS v_read_items_issue_id = ROW_COUNT;
    UPDATE public.reader_history_read_operation_items r
       SET thread_id = NULL
     WHERE r.thread_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.thread_id);
    GET DIAGNOSTICS v_read_items_thread_id = ROW_COUNT;
    PERFORM set_config('comic_pile.reader_history_maintenance', '', true);
    RAISE NOTICE 'reader_history corrections/read-items archives unlinked: % corrections.id, % corrections.issue_id, % corrections.created_by, % read_items.id, % read_items.operation_id, % read_items.issue_id, % read_items.thread_id',
        v_corrections_id, v_corrections_issue_id, v_corrections_created_by,
        v_read_items_id, v_read_items_operation_id, v_read_items_issue_id, v_read_items_thread_id;
END
$$;

-- Link columns may only move from a value to NULL when every other column is
-- unchanged: ON DELETE SET NULL performs exactly such updates when a live row
-- is deleted, and the trigger cannot distinguish an FK-driven nullification
-- from ordinary DML.

CREATE OR REPLACE FUNCTION public.reader_history_metadata_corrections_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;
    IF TG_OP = 'DELETE' AND public.account_purge_active() THEN
        RETURN OLD;
    END IF;
    IF TG_OP = 'UPDATE'
       AND NEW.history_record_id IS NOT DISTINCT FROM OLD.history_record_id
       AND NEW.reason IS NOT DISTINCT FROM OLD.reason
       AND NEW.archived_at IS NOT DISTINCT FROM OLD.archived_at
       AND NEW.field_name IS NOT DISTINCT FROM OLD.field_name
       AND NEW.provider_value IS NOT DISTINCT FROM OLD.provider_value
       AND NEW.canonical_value IS NOT DISTINCT FROM OLD.canonical_value
       AND NEW.provenance IS NOT DISTINCT FROM OLD.provenance
       AND NEW.reverted_at IS NOT DISTINCT FROM OLD.reverted_at
       AND NEW.created_at IS NOT DISTINCT FROM OLD.created_at
       AND NEW.updated_at IS NOT DISTINCT FROM OLD.updated_at
       AND (NEW.id IS NOT DISTINCT FROM OLD.id OR (OLD.id IS NOT NULL AND NEW.id IS NULL))
       AND (NEW.issue_id IS NOT DISTINCT FROM OLD.issue_id OR (OLD.issue_id IS NOT NULL AND NEW.issue_id IS NULL))
       AND (NEW.created_by IS NOT DISTINCT FROM OLD.created_by OR (OLD.created_by IS NOT NULL AND NEW.created_by IS NULL))
    THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION
        'reader history archive rows are insert-only; set comic_pile.reader_history_maintenance=on only for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

DROP TRIGGER tr_reader_history_metadata_corrections_immutable ON public.reader_history_metadata_corrections;
CREATE TRIGGER tr_reader_history_metadata_corrections_immutable
    BEFORE UPDATE OR DELETE ON public.reader_history_metadata_corrections
    FOR EACH ROW EXECUTE FUNCTION public.reader_history_metadata_corrections_immutable();

CREATE OR REPLACE FUNCTION public.reader_history_read_operation_items_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;
    IF TG_OP = 'DELETE' AND public.account_purge_active() THEN
        RETURN OLD;
    END IF;
    IF TG_OP = 'UPDATE'
       AND NEW.history_record_id IS NOT DISTINCT FROM OLD.history_record_id
       AND NEW.reason IS NOT DISTINCT FROM OLD.reason
       AND NEW.archived_at IS NOT DISTINCT FROM OLD.archived_at
       AND NEW.issue_number IS NOT DISTINCT FROM OLD.issue_number
       AND NEW.previous_status IS NOT DISTINCT FROM OLD.previous_status
       AND NEW.previous_read_at IS NOT DISTINCT FROM OLD.previous_read_at
       AND (NEW.id IS NOT DISTINCT FROM OLD.id OR (OLD.id IS NOT NULL AND NEW.id IS NULL))
       AND (NEW.operation_id IS NOT DISTINCT FROM OLD.operation_id OR (OLD.operation_id IS NOT NULL AND NEW.operation_id IS NULL))
       AND (NEW.issue_id IS NOT DISTINCT FROM OLD.issue_id OR (OLD.issue_id IS NOT NULL AND NEW.issue_id IS NULL))
       AND (NEW.thread_id IS NOT DISTINCT FROM OLD.thread_id OR (OLD.thread_id IS NOT NULL AND NEW.thread_id IS NULL))
    THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION
        'reader history archive rows are insert-only; set comic_pile.reader_history_maintenance=on only for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

DROP TRIGGER tr_reader_history_read_operation_items_immutable ON public.reader_history_read_operation_items;
CREATE TRIGGER tr_reader_history_read_operation_items_immutable
    BEFORE UPDATE OR DELETE ON public.reader_history_read_operation_items
    FOR EACH ROW EXECUTE FUNCTION public.reader_history_read_operation_items_immutable();

ALTER TABLE public.reader_history_metadata_corrections
    ADD CONSTRAINT reader_history_metadata_corrections_id_fkey
        FOREIGN KEY (id) REFERENCES public.issue_metadata_corrections(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_metadata_corrections_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_metadata_corrections_created_by_fkey
        FOREIGN KEY (created_by) REFERENCES public.users(id) ON DELETE SET NULL;

ALTER TABLE public.reader_history_read_operation_items
    ADD CONSTRAINT reader_history_read_operation_items_id_fkey
        FOREIGN KEY (id) REFERENCES public.issue_read_operation_items(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_read_operation_items_operation_id_fkey
        FOREIGN KEY (operation_id) REFERENCES public.issue_read_operations(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_read_operation_items_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_read_operation_items_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

CREATE INDEX ix_reader_history_metadata_corrections_id_fk
    ON public.reader_history_metadata_corrections(id);
CREATE INDEX ix_reader_history_metadata_corrections_issue_id_fk
    ON public.reader_history_metadata_corrections(issue_id);
CREATE INDEX ix_reader_history_metadata_corrections_created_by_fk
    ON public.reader_history_metadata_corrections(created_by);
CREATE INDEX ix_reader_history_read_operation_items_id_fk
    ON public.reader_history_read_operation_items(id);
CREATE INDEX ix_reader_history_read_operation_items_operation_id_fk
    ON public.reader_history_read_operation_items(operation_id);
CREATE INDEX ix_reader_history_read_operation_items_issue_id_fk
    ON public.reader_history_read_operation_items(issue_id);
CREATE INDEX ix_reader_history_read_operation_items_thread_id_fk
    ON public.reader_history_read_operation_items(thread_id);

COMMENT ON COLUMN public.reader_history_metadata_corrections.id IS NULL;
COMMENT ON COLUMN public.reader_history_metadata_corrections.issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_metadata_corrections.created_by IS NULL;
COMMENT ON COLUMN public.reader_history_read_operation_items.id IS NULL;
COMMENT ON COLUMN public.reader_history_read_operation_items.operation_id IS NULL;
COMMENT ON COLUMN public.reader_history_read_operation_items.issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_read_operation_items.thread_id IS NULL;
