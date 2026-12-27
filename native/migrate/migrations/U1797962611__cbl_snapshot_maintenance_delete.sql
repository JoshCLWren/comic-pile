-- #7843: allow guarded owner deletes of global CBL personal-state snapshots.
--
-- The snapshot rows are immutable during normal operation. A maintenance
-- transaction may opt into DELETE (for account cleanup) by setting
-- comic_pile.cbl_snapshot_maintenance = on for the transaction. UPDATE stays
-- refused in every case. Detail-table insert-only triggers already allow
-- cascaded deletes from the parent.

CREATE OR REPLACE FUNCTION public.prevent_global_cbl_personal_state_snapshot_mutation()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF TG_OP = 'DELETE'
        AND current_setting('comic_pile.cbl_snapshot_maintenance', true) = 'on'
    THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'global_cbl_personal_state_snapshots are immutable';
END;
$$;
