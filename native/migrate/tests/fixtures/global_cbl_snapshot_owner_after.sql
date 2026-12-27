DO $$
BEGIN
    IF (SELECT count(*) FROM public.global_cbl_migration_snapshots WHERE id IN (7598011, 7598012) AND user_id = 7598001) <> 2
        OR EXISTS (SELECT 1 FROM public.global_cbl_migration_snapshots WHERE id IN (7598011, 7598012) AND snapshot_json IS DISTINCT FROM public.global_cbl_migration_snapshot_json(id)) THEN
        RAISE EXCEPTION 'valid/proven snapshot owners or historical contents changed';
    END IF;
    IF NOT EXISTS (
        SELECT FROM pg_index i JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = i.indkey[0]
        WHERE i.indrelid = 'public.global_cbl_migration_snapshots'::regclass
          AND a.attname = 'user_id' AND i.indisvalid AND i.indpred IS NULL
    ) THEN RAISE EXCEPTION 'missing leading owner index'; END IF;
    IF EXISTS (
        SELECT FROM pg_attribute a WHERE a.attrelid = 'public.global_cbl_migration_snapshots'::regclass
          AND a.attname = 'user_id' AND col_description(a.attrelid, a.attnum) LIKE 'legacy:%'
    ) THEN RAISE EXCEPTION 'legacy exemption still present'; END IF;
    BEGIN
        UPDATE public.global_cbl_migration_snapshots SET user_id = -7598999 WHERE id = 7598012;
        RAISE EXCEPTION 'missing owner was accepted';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
END;
$$;
-- Move the live list away from its original reader: deleting reader A can
-- now remove snapshot 12 ONLY via the new owner FK, not via list deletion.
UPDATE public.custom_cbl_lists SET user_id = 7598002 WHERE id = 7598012;
DELETE FROM public.users WHERE id = 7598001;
DO $$
BEGIN
    IF NOT EXISTS (SELECT FROM public.custom_cbl_lists WHERE id = 7598012)
       OR EXISTS (SELECT FROM public.global_cbl_migration_snapshots WHERE id = 7598012)
       OR EXISTS (SELECT FROM public.global_cbl_migration_snapshot_fields WHERE snapshot_id = 7598012)
    THEN RAISE EXCEPTION 'personal-list or snapshot owner cascade regressed'; END IF;
END;
$$;
