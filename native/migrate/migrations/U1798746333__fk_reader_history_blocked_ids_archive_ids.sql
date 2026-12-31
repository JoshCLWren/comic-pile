-- #7598 (issue #8314): reader_history_blocked_thread_ids.blocked_thread_id
-- and reader_history_blocked_issue_ids.blocked_issue_id are real foreign keys.
-- These child rows are insert-only snapshots of a thread's blocked ids that
-- must survive deletion of the referenced live rows, so each link uses
-- ON DELETE SET NULL: the archive row is kept and only the link is dropped.
-- Column semantics:
--   reader_history_blocked_thread_ids.blocked_thread_id -> threads(id)
--   reader_history_blocked_issue_ids.blocked_issue_id   -> issues(id)
-- The legacy: #7598 comments on these columns are removed.
-- The typed archive writer in U1798746331__fk_reader_history_mappings_archive_ids.sql
-- already guards these branches against dangling snapshot links.

LOCK TABLE public.reader_history_blocked_thread_ids IN SHARE ROW EXCLUSIVE MODE;
LOCK TABLE public.reader_history_blocked_issue_ids IN SHARE ROW EXCLUSIVE MODE;

-- Null dangling links in existing archive rows so the new foreign keys can be
-- added without violating them. No archive row is deleted.

DO $$
DECLARE
    v_blocked_thread_id bigint;
    v_blocked_issue_id bigint;
BEGIN
    PERFORM set_config('comic_pile.reader_history_maintenance', 'on', true);
    UPDATE public.reader_history_blocked_thread_ids r
       SET blocked_thread_id = NULL
     WHERE r.blocked_thread_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.blocked_thread_id);
    GET DIAGNOSTICS v_blocked_thread_id = ROW_COUNT;
    UPDATE public.reader_history_blocked_issue_ids r
       SET blocked_issue_id = NULL
     WHERE r.blocked_issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues t WHERE t.id = r.blocked_issue_id);
    GET DIAGNOSTICS v_blocked_issue_id = ROW_COUNT;
    PERFORM set_config('comic_pile.reader_history_maintenance', '', true);
    RAISE NOTICE 'reader_history blocked-id archives unlinked: % blocked_thread_id, % blocked_issue_id',
        v_blocked_thread_id, v_blocked_issue_id;
END
$$;

-- Link columns may only move from a value to NULL when every other column is
-- unchanged: ON DELETE SET NULL performs exactly such updates when a live row
-- is deleted, and the trigger cannot distinguish an FK-driven nullification
-- from ordinary DML.

CREATE OR REPLACE FUNCTION public.reader_history_blocked_thread_ids_immutable()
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
       AND NEW."position" IS NOT DISTINCT FROM OLD."position"
       AND (NEW.blocked_thread_id IS NOT DISTINCT FROM OLD.blocked_thread_id
            OR (OLD.blocked_thread_id IS NOT NULL AND NEW.blocked_thread_id IS NULL))
    THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION
        'reader history archive rows are insert-only; set comic_pile.reader_history_maintenance=on only for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

DROP TRIGGER tr_reader_history_blocked_thread_ids_immutable ON public.reader_history_blocked_thread_ids;
CREATE TRIGGER tr_reader_history_blocked_thread_ids_immutable
    BEFORE UPDATE OR DELETE ON public.reader_history_blocked_thread_ids
    FOR EACH ROW EXECUTE FUNCTION public.reader_history_blocked_thread_ids_immutable();

CREATE OR REPLACE FUNCTION public.reader_history_blocked_issue_ids_immutable()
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
       AND NEW."position" IS NOT DISTINCT FROM OLD."position"
       AND (NEW.blocked_issue_id IS NOT DISTINCT FROM OLD.blocked_issue_id
            OR (OLD.blocked_issue_id IS NOT NULL AND NEW.blocked_issue_id IS NULL))
    THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION
        'reader history archive rows are insert-only; set comic_pile.reader_history_maintenance=on only for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

DROP TRIGGER tr_reader_history_blocked_issue_ids_immutable ON public.reader_history_blocked_issue_ids;
CREATE TRIGGER tr_reader_history_blocked_issue_ids_immutable
    BEFORE UPDATE OR DELETE ON public.reader_history_blocked_issue_ids
    FOR EACH ROW EXECUTE FUNCTION public.reader_history_blocked_issue_ids_immutable();

ALTER TABLE public.reader_history_blocked_thread_ids
    ADD CONSTRAINT reader_history_blocked_thread_ids_blocked_thread_id_fkey
        FOREIGN KEY (blocked_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

ALTER TABLE public.reader_history_blocked_issue_ids
    ADD CONSTRAINT reader_history_blocked_issue_ids_blocked_issue_id_fkey
        FOREIGN KEY (blocked_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

CREATE INDEX ix_reader_history_blocked_thread_ids_blocked_thread_id_fk
    ON public.reader_history_blocked_thread_ids(blocked_thread_id);
CREATE INDEX ix_reader_history_blocked_issue_ids_blocked_issue_id_fk
    ON public.reader_history_blocked_issue_ids(blocked_issue_id);

COMMENT ON COLUMN public.reader_history_blocked_thread_ids.blocked_thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_blocked_issue_ids.blocked_issue_id IS NULL;
