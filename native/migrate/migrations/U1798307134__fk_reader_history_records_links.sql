-- #7598: reader_history_records.user_id/thread_id/issue_id are real foreign
-- keys. This is an append-only audit journal (V24): history must survive
-- deletion of the subject, so these links use ON DELETE SET NULL. The row is
-- preserved; only the dangling link is dropped.
--
-- The immutable trigger (V24) blocks all UPDATEs except maintenance mode.
-- ON DELETE SET NULL is an UPDATE performed by the FK action, so the trigger
-- must permit only the narrow case where every non-link column is unchanged
-- and link columns only move from a value to NULL.
--
-- source_id remains a polymorphic reference (source_table + source_id) and is
-- tracked separately; this migration does not claim that column.
LOCK TABLE public.reader_history_records IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_users bigint;
    missing_threads bigint;
    missing_issues bigint;
BEGIN
    SELECT count(*) INTO missing_users
    FROM public.reader_history_records r
    WHERE r.user_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.users u WHERE u.id = r.user_id);
    SELECT count(*) INTO missing_threads
    FROM public.reader_history_records r
    WHERE r.thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.thread_id);
    SELECT count(*) INTO missing_issues
    FROM public.reader_history_records r
    WHERE r.issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = r.issue_id);
    IF missing_users <> 0 OR missing_threads <> 0 OR missing_issues <> 0 THEN
        RAISE EXCEPTION 'reader_history_records orphan links: % user_id, % thread_id, % issue_id; no rows changed',
            missing_users, missing_threads, missing_issues;
    END IF;
END
$$;

CREATE OR REPLACE FUNCTION public.reader_history_records_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;

    -- Allow only FK-driven SET NULL on link columns: every other column must be
    -- identical and each link column may only change from a value to NULL.
    IF TG_OP = 'UPDATE'
       AND NEW.id = OLD.id
       AND NEW.source_table = OLD.source_table
       AND NEW.source_id = OLD.source_id
       AND NEW.operation = OLD.operation
       AND NEW.reason = OLD.reason
       AND NEW.issue_number IS NOT DISTINCT FROM OLD.issue_number
       AND NEW.event_type IS NOT DISTINCT FROM OLD.event_type
       AND NEW.rating IS NOT DISTINCT FROM OLD.rating
       AND NEW.occurred_at IS NOT DISTINCT FROM OLD.occurred_at
       AND NEW.row_data = OLD.row_data
       AND NEW.recorded_at = OLD.recorded_at
       AND (NEW.user_id IS NOT DISTINCT FROM OLD.user_id
            OR (OLD.user_id IS NOT NULL AND NEW.user_id IS NULL))
       AND (NEW.thread_id IS NOT DISTINCT FROM OLD.thread_id
            OR (OLD.thread_id IS NOT NULL AND NEW.thread_id IS NULL))
       AND (NEW.issue_id IS NOT DISTINCT FROM OLD.issue_id
            OR (OLD.issue_id IS NOT NULL AND NEW.issue_id IS NULL))
    THEN
        RETURN NEW;
    END IF;

    RAISE EXCEPTION
        'reader_history_records is append-only; the schema owner must set comic_pile.reader_history_maintenance=on for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

ALTER TABLE public.reader_history_records
    ADD CONSTRAINT reader_history_records_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

CREATE INDEX ix_reader_history_records_user_id_fk
    ON public.reader_history_records(user_id);
CREATE INDEX ix_reader_history_records_thread_id_fk
    ON public.reader_history_records(thread_id);
CREATE INDEX ix_reader_history_records_issue_id_fk
    ON public.reader_history_records(issue_id);

COMMENT ON COLUMN public.reader_history_records.user_id IS NULL;
COMMENT ON COLUMN public.reader_history_records.thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_records.issue_id IS NULL;
