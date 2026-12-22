-- Drop legacy JSON columns normalized by #7652-#7655 (#7662).
--
-- Additive moves (#7652-#7655) copied the data into typed tables and the app
-- now reads/writes only those tables. This migration refuses to drop when any
-- row still has JSON data missing from the typed tables, then drops exactly the
-- listed columns. Nothing else.

DO $drop_guard$
DECLARE
    missing_count bigint;
BEGIN
    -- reading_abandonment_operations.preview (#7652)
    SELECT count(*) INTO missing_count
    FROM public.reading_abandonment_operations o
    WHERE o.preview IS NOT NULL
      AND NOT EXISTS (
          SELECT 1
          FROM public.reading_abandonment_previews p
          WHERE p.operation_id = o.id
      );
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'refusing to drop reading_abandonment_operations.preview: % row(s) have preview data missing from typed tables',
            missing_count;
    END IF;

    -- delivery_records.metadata_json (#7653)
    SELECT count(*) INTO missing_count
    FROM public.delivery_records d
    LEFT JOIN (
        SELECT m.delivery_record_id,
               COALESCE(jsonb_object_agg(
                   m.metadata_key,
                   CASE m.value_type
                       WHEN 'string' THEN to_jsonb(m.value_text)
                       WHEN 'number' THEN to_jsonb(m.value_number)
                       WHEN 'boolean' THEN to_jsonb(m.value_boolean)
                       ELSE 'null'::jsonb
                   END
               ), '{}'::jsonb) AS rebuilt
        FROM public.delivery_record_metadata m
        GROUP BY m.delivery_record_id
    ) typed ON typed.delivery_record_id = d.id
    WHERE COALESCE(typed.rebuilt, '{}'::jsonb) IS DISTINCT FROM d.metadata_json::jsonb;
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'refusing to drop delivery_records.metadata_json: % row(s) have metadata not represented in delivery_record_metadata',
            missing_count;
    END IF;

    -- issue_duplicate_reconciliations.details / undo_snapshot (#7654)
    SELECT count(*) INTO missing_count
    FROM public.issue_duplicate_reconciliations r
    WHERE
        (r.undo_snapshot IS NOT NULL AND NOT EXISTS (
            SELECT 1
            FROM public.issue_duplicate_reconciliation_undo_issues u
            WHERE u.reconciliation_id = r.id
        ))
        OR EXISTS (
            SELECT 1
            FROM jsonb_array_elements_text(COALESCE(r.details->'moved_event_ids', '[]'::jsonb)) AS v(id)
            WHERE NOT EXISTS (
                SELECT 1 FROM public.issue_duplicate_reconciliation_moved_events m
                WHERE m.reconciliation_id = r.id AND m.event_id = (v.id)::integer
            )
        )
        OR EXISTS (
            SELECT 1
            FROM jsonb_array_elements_text(COALESCE(r.details->'moved_mapping_ids', '[]'::jsonb)) AS v(id)
            WHERE NOT EXISTS (
                SELECT 1 FROM public.issue_duplicate_reconciliation_moved_mappings m
                WHERE m.reconciliation_id = r.id AND m.mapping_id = (v.id)::integer
            )
        )
        OR EXISTS (
            SELECT 1
            FROM jsonb_array_elements_text(COALESCE(r.details->'moved_list_entry_ids', '[]'::jsonb)) AS v(id)
            WHERE NOT EXISTS (
                SELECT 1 FROM public.issue_duplicate_reconciliation_moved_list_entries m
                WHERE m.reconciliation_id = r.id AND m.entry_id = (v.id)::integer
            )
        )
        OR EXISTS (
            SELECT 1
            FROM jsonb_array_elements(COALESCE(r.details->'suppressed_duplicate_issue_ids', '[]'::jsonb)) AS v(value)
            WHERE jsonb_typeof(v.value) = 'number'
              AND NOT EXISTS (
                  SELECT 1 FROM public.issue_duplicate_reconciliation_suppressed_issues s
                  WHERE s.reconciliation_id = r.id AND s.issue_id = (v.value #>> '{}')::integer
              )
        )
        OR EXISTS (
            SELECT 1
            FROM jsonb_array_elements(COALESCE(r.details->'warnings', '[]'::jsonb)) WITH ORDINALITY AS w(value, ord)
            WHERE NOT EXISTS (
                SELECT 1 FROM public.issue_duplicate_reconciliation_warnings x
                WHERE x.reconciliation_id = r.id
                  AND x.ordinal = (w.ord - 1)::integer
                  AND x.message = w.value #>> '{}'
            )
        );
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'refusing to drop issue_duplicate_reconciliations details/undo_snapshot: % row(s) have JSON data not represented in typed tables',
            missing_count;
    END IF;

    -- release_sync_runs.failures / user_failures (#7655)
    SELECT count(*) INTO missing_count
    FROM public.release_sync_runs r
    WHERE (jsonb_array_length(COALESCE(r.failures::jsonb, '[]'::jsonb))
           <> (SELECT count(*) FROM public.release_sync_run_failures f WHERE f.run_id = r.id AND f.kind = 'source'))
       OR (jsonb_array_length(COALESCE(r.user_failures::jsonb, '[]'::jsonb))
           <> (SELECT count(*) FROM public.release_sync_run_failures f WHERE f.run_id = r.id AND f.kind = 'user'));
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'refusing to drop release_sync_runs failures/user_failures: % row(s) have JSON data not represented in release_sync_run_failures',
            missing_count;
    END IF;
END
$drop_guard$;

ALTER TABLE public.reading_abandonment_operations DROP COLUMN preview;
ALTER TABLE public.delivery_records DROP COLUMN metadata_json;
ALTER TABLE public.issue_duplicate_reconciliations DROP COLUMN details;
ALTER TABLE public.issue_duplicate_reconciliations DROP COLUMN undo_snapshot;
ALTER TABLE public.release_sync_runs DROP COLUMN failures;
ALTER TABLE public.release_sync_runs DROP COLUMN user_failures;
