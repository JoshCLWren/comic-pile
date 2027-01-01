-- Series publication uses series_publication_status. The issue backfill
-- uses metron_issue_facts, variants, reprints and its own checkpoint.
-- The separate Metron series table has no reader or writer.
SET LOCAL lock_timeout = '5s';
LOCK TABLE public.metron_series_facts, public.migration_data_deletion_audit
    IN ACCESS EXCLUSIVE MODE;

DO $retire$
BEGIN
    IF EXISTS (SELECT FROM public.metron_series_facts) THEN
        RAISE EXCEPTION 'Metron series facts populated, review before retiring';
    END IF;

    -- Preserve the complete historical receipt here. Fresh databases have
    -- no receipt. An additional or changed receipt requires another review.
    IF EXISTS (
        SELECT id, migration_revision, resource, row_count, recorded_at
        FROM public.migration_data_deletion_audit
        EXCEPT ALL
        SELECT 1, '7f41d0a9c2e1', 'reviews', 21::bigint,
               TIMESTAMPTZ '2026-08-05 23:32:00.113497+00'
    ) THEN
        RAISE EXCEPTION 'Unexpected migration audit history, refusing retirement';
    END IF;
END;
$retire$;

DROP TABLE public.metron_series_facts, public.migration_data_deletion_audit RESTRICT;
