-- #7657 follow-up: U1798310288 dropped reader_history_records.row_data but
-- did not update reader_history_records_immutable(), which still compared
-- NEW.row_data = OLD.row_data. That breaks any FK-driven ON DELETE SET NULL
-- update (and any ordinary update the trigger inspects) because the dropped
-- column no longer exists on NEW/OLD.
--
-- Recreate the trigger function with the same link-nullification guard,
-- minus the dropped row_data comparison.
CREATE OR REPLACE FUNCTION public.reader_history_records_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;

    -- A sanctioned account purge (#7618) removes the account's rows. The
    -- nested IF keeps the function call out of the UPDATE path.
    IF TG_OP = 'DELETE' THEN
        IF public.account_purge_active() THEN
            RETURN OLD;
        END IF;
    END IF;

    -- Link columns may only move from a value to NULL, and only when every
    -- other column is unchanged. This narrow allowance is required: ON DELETE
    -- SET NULL foreign keys on user_id/thread_id/issue_id perform exactly such
    -- updates when a referenced subject is deleted, and the trigger cannot tell
    -- an FK-driven nullification apart from ordinary DML. Direct link-column
    -- nulling is therefore not separately rejected by the trigger; in production
    -- it is blocked because INSERT/UPDATE/DELETE on this journal are revoked
    -- from PUBLIC (the SECURITY DEFINER archive triggers and purge_account are
    -- the only writers). The maintenance setting still permits intentional
    -- retention migrations.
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
