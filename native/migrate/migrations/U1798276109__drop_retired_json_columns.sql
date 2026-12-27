-- #7662 step 2 of 2: drop the retired JSON columns of four tables.
--
-- Step 1 (#7867, live since 2026-12-23) stopped every read and write of these
-- columns, and scripts/check_no_legacy_json_column_refs.py blocks new ones:
--   reading_abandonment_operations.preview
--   delivery_records.metadata_json
--   issue_duplicate_reconciliations.details, undo_snapshot
--   release_sync_runs.failures, user_failures
--
-- The guard below reads the values and refuses the drop if any document holds
-- data that the typed tables do not hold:
--   - release_sync_runs: each non-empty failure document must equal the list
--     rebuilt from release_sync_run_failures, in ordinal order.
--   - The other three tables have no writer of these columns since step 1, so
--     any non-empty document there is data that the drop would lose.
-- Production check on 2026-12-26 (read only): the first three tables have no
-- rows, and all 5 release sync runs hold '[]' in both columns.
SET LOCAL lock_timeout = '5s';

DO $drop_retired_json_guard$
DECLARE
    bad bigint;
    first_id bigint;
BEGIN
    SELECT count(*), min(r.id) INTO bad, first_id
    FROM public.release_sync_runs r
    WHERE (r.failures <> '[]'::jsonb AND r.failures IS DISTINCT FROM (
               SELECT coalesce(jsonb_agg(jsonb_build_object(
                          'source_id', f.source_id,
                          'reading_list_id', f.reading_list_id,
                          'thread_id', f.thread_id,
                          'volume_id', f.volume_id,
                          'error', f.message) ORDER BY f.ordinal), '[]'::jsonb)
               FROM public.release_sync_run_failures f
               WHERE f.run_id = r.id AND f.kind = 'source'))
       OR (r.user_failures <> '[]'::jsonb AND r.user_failures IS DISTINCT FROM (
               SELECT coalesce(jsonb_agg(jsonb_build_object(
                          'user_id', f.user_id,
                          'error', f.message) ORDER BY f.ordinal), '[]'::jsonb)
               FROM public.release_sync_run_failures f
               WHERE f.run_id = r.id AND f.kind = 'user'));
    IF bad > 0 THEN
        RAISE EXCEPTION '#7662 drop refused: % release sync runs have failures that differ from the typed rows (first id %)',
            bad, first_id;
    END IF;

    SELECT count(*), min(id) INTO bad, first_id
    FROM public.reading_abandonment_operations
    WHERE preview IS NOT NULL AND preview::jsonb NOT IN ('{}'::jsonb, 'null'::jsonb);
    IF bad > 0 THEN
        RAISE EXCEPTION '#7662 drop refused: % reading abandonment operations hold a preview document (first id %)',
            bad, first_id;
    END IF;

    SELECT count(*), min(id) INTO bad, first_id
    FROM public.delivery_records
    WHERE metadata_json::jsonb NOT IN ('{}'::jsonb, 'null'::jsonb);
    IF bad > 0 THEN
        RAISE EXCEPTION '#7662 drop refused: % delivery records hold a metadata document (first id %)',
            bad, first_id;
    END IF;

    SELECT count(*), min(id) INTO bad, first_id
    FROM public.issue_duplicate_reconciliations
    WHERE details <> '{}'::jsonb
       OR (undo_snapshot IS NOT NULL AND undo_snapshot <> 'null'::jsonb);
    IF bad > 0 THEN
        RAISE EXCEPTION '#7662 drop refused: % duplicate reconciliations hold a details or undo document (first id %)',
            bad, first_id;
    END IF;
END
$drop_retired_json_guard$;

ALTER TABLE public.reading_abandonment_operations DROP COLUMN preview;
ALTER TABLE public.delivery_records DROP COLUMN metadata_json;
ALTER TABLE public.issue_duplicate_reconciliations
    DROP COLUMN details,
    DROP COLUMN undo_snapshot;
ALTER TABLE public.release_sync_runs
    DROP COLUMN failures,
    DROP COLUMN user_failures;
