DO $$
BEGIN
    IF (SELECT count(*) FROM public.global_cbl_migration_snapshots WHERE id BETWEEN 7598011 AND 7598013) <> 3
        OR (SELECT count(*) FROM public.global_cbl_migration_snapshots WHERE user_id = -7598999) <> 2 THEN
        RAISE EXCEPTION 'failed upgrade discarded history or committed a partial repair';
    END IF;
END;
$$;
-- Remove the deliberately ambiguous fixture via its real list, leaving
-- precisely one proven orphan and one valid row to migrate.
DELETE FROM public.custom_cbl_lists WHERE id = 7598013;
