-- #7661: drop the JSON columns normalized by #7647-#7651.
--
-- Prerequisite: the additive moves copied every value into typed tables and
-- the app now reads and writes only those tables. This migration refuses to
-- drop when any row still has JSON data missing from the typed tables, then
-- drops exactly the listed columns and the dual-write triggers/functions that
-- referenced them. Nothing else.

DO $drop_guard$
DECLARE
    missing_count bigint;
BEGIN
    -- custom_cbl_replacement_snapshots (before/after/response/undo) (#7647)
    SELECT count(*) INTO missing_count
    FROM public.custom_cbl_replacement_snapshots s
    WHERE NOT EXISTS (
        SELECT 1 FROM public.cbl_replacement_states rs
        WHERE rs.snapshot_id = s.id AND rs.side = 'before'
    )
    OR NOT EXISTS (
        SELECT 1 FROM public.cbl_replacement_states rs
        WHERE rs.snapshot_id = s.id AND rs.side = 'after'
    );
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'refusing to drop custom_cbl_replacement_snapshots JSON columns: % snapshot row(s) missing typed state',
            missing_count;
    END IF;

    -- catalog_commit_receipts.response_json (#7648)
    SELECT count(*) INTO missing_count
    FROM public.catalog_commit_receipts r
    WHERE COALESCE(jsonb_array_length(COALESCE(r.response_json::jsonb -> 'confirmed_issue_ids', '[]'::jsonb)), 0)
          <> (SELECT count(*) FROM public.catalog_commit_receipt_issues i
              WHERE i.receipt_id = r.id AND i.outcome = 'confirmed')
       OR COALESCE(jsonb_array_length(COALESCE(r.response_json::jsonb -> 'already_confirmed_issue_ids', '[]'::jsonb)), 0)
          <> (SELECT count(*) FROM public.catalog_commit_receipt_issues i
              WHERE i.receipt_id = r.id AND i.outcome = 'already_confirmed')
       OR COALESCE(jsonb_array_length(COALESCE(r.response_json::jsonb -> 'needs_review_issue_ids', '[]'::jsonb)), 0)
          <> (SELECT count(*) FROM public.catalog_commit_receipt_issues i
              WHERE i.receipt_id = r.id AND i.outcome = 'needs_review')
       OR COALESCE(jsonb_array_length(COALESCE(r.response_json::jsonb -> 'hydration_queued_issue_ids', '[]'::jsonb)), 0)
          <> (SELECT count(*) FROM public.catalog_commit_receipt_issues i
              WHERE i.receipt_id = r.id AND i.outcome = 'hydration_queued')
       OR COALESCE(jsonb_array_length(COALESCE(r.response_json::jsonb -> 'cover_outcomes', '[]'::jsonb)), 0)
          <> (SELECT count(*) FROM public.catalog_commit_receipt_covers c
              WHERE c.receipt_id = r.id);
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'refusing to drop catalog_commit_receipts.response_json: % receipt(s) have JSON data not represented in typed tables',
            missing_count;
    END IF;

    -- cbl_adoption_receipts.response_json (#7648)
    SELECT count(*) INTO missing_count
    FROM public.cbl_adoption_receipts r
    WHERE r.response_json IS NOT NULL
      AND (
        COALESCE(jsonb_array_length(COALESCE(r.response_json -> 'created_positions', '[]'::jsonb)), 0)
          <> (SELECT count(*) FROM public.cbl_adoption_receipt_positions p
              WHERE p.receipt_id = r.id AND p.outcome = 'created')
        OR COALESCE(jsonb_array_length(COALESCE(r.response_json -> 'reused_positions', '[]'::jsonb)), 0)
          <> (SELECT count(*) FROM public.cbl_adoption_receipt_positions p
              WHERE p.receipt_id = r.id AND p.outcome = 'reused')
        OR COALESCE(jsonb_array_length(COALESCE(r.response_json -> 'unresolved_positions', '[]'::jsonb)), 0)
          <> (SELECT count(*) FROM public.cbl_adoption_receipt_positions p
              WHERE p.receipt_id = r.id AND p.outcome = 'unresolved')
        OR COALESCE(jsonb_array_length(COALESCE(r.response_json -> 'excluded_positions', '[]'::jsonb)), 0)
          <> (SELECT count(*) FROM public.cbl_adoption_receipt_positions p
              WHERE p.receipt_id = r.id AND p.outcome = 'excluded')
        OR COALESCE(jsonb_array_length(COALESCE(r.response_json -> 'overlap_decisions', '[]'::jsonb)), 0)
          <> (SELECT count(*) FROM public.cbl_adoption_receipt_overlap_decisions d
              WHERE d.receipt_id = r.id)
      );
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'refusing to drop cbl_adoption_receipts.response_json: % receipt(s) have JSON data not represented in typed tables',
            missing_count;
    END IF;

    -- custom_cbl_source_links selections/overlap (#7650)
    -- Only check that typed rows exist when the JSON carried data.
    SELECT count(*) INTO missing_count
    FROM public.custom_cbl_source_links l
    WHERE (l.selections_json IS NOT NULL AND l.selections_json <> 'null'::jsonb
           AND NOT EXISTS (SELECT 1 FROM public.cbl_source_link_entry_decisions e WHERE e.link_id = l.id)
           AND jsonb_typeof(l.selections_json -> 'entry_decisions') = 'object'
           AND (SELECT count(*) FROM jsonb_object_keys(COALESCE(l.selections_json -> 'entry_decisions', '{}'::jsonb))) > 0)
       OR (l.overlap_decisions_json IS NOT NULL AND l.overlap_decisions_json <> 'null'::jsonb
           AND jsonb_typeof(l.overlap_decisions_json) = 'array'
           AND jsonb_array_length(l.overlap_decisions_json) > 0
           AND NOT EXISTS (SELECT 1 FROM public.cbl_source_link_overlap_decisions o WHERE o.link_id = l.id));
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'refusing to drop custom_cbl_source_links JSON columns: % link(s) have JSON data missing from typed tables',
            missing_count;
    END IF;

    -- global_cbl_personal_state_snapshots (#7651)
    SELECT count(*) INTO missing_count
    FROM public.global_cbl_personal_state_snapshots s
    WHERE NOT EXISTS (
        SELECT 1 FROM public.global_cbl_personal_snapshot_copies c
        WHERE c.snapshot_id = s.id
    );
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'refusing to drop global_cbl_personal_state_snapshots JSON columns: % snapshot(s) missing typed copy',
            missing_count;
    END IF;

    -- global_cbl_migration_snapshots (#7651)
    SELECT count(*) INTO missing_count
    FROM public.global_cbl_migration_snapshots s
    WHERE NOT EXISTS (
        SELECT 1 FROM public.global_cbl_migration_snapshot_fields f
        WHERE f.snapshot_id = s.id
    );
    IF missing_count > 0 THEN
        RAISE EXCEPTION
            'refusing to drop global_cbl_migration_snapshots.snapshot_json: % snapshot(s) missing typed fields',
            missing_count;
    END IF;
END
$drop_guard$;

-- Remove the dual-write triggers/functions that referenced the dropped columns.
DROP TRIGGER IF EXISTS tr_global_cbl_personal_state_snapshots_copy
    ON public.global_cbl_personal_state_snapshots;
DROP TRIGGER IF EXISTS tr_global_cbl_migration_snapshots_copy
    ON public.global_cbl_migration_snapshots;
DROP FUNCTION IF EXISTS public.global_cbl_personal_state_snapshot_copy_trigger();
DROP FUNCTION IF EXISTS public.global_cbl_migration_snapshot_copy_trigger();
DROP FUNCTION IF EXISTS public.global_cbl_copy_personal_state_snapshot(integer);
DROP FUNCTION IF EXISTS public.global_cbl_copy_migration_snapshot(integer);

ALTER TABLE public.custom_cbl_replacement_snapshots DROP COLUMN IF EXISTS before_state_json;
ALTER TABLE public.custom_cbl_replacement_snapshots DROP COLUMN IF EXISTS after_state_json;
ALTER TABLE public.custom_cbl_replacement_snapshots DROP COLUMN IF EXISTS response_json;
ALTER TABLE public.custom_cbl_replacement_snapshots DROP COLUMN IF EXISTS undo_response_json;

ALTER TABLE public.catalog_commit_receipts DROP COLUMN IF EXISTS response_json;

ALTER TABLE public.cbl_adoption_receipts DROP COLUMN IF EXISTS response_json;

ALTER TABLE public.custom_cbl_source_links DROP COLUMN IF EXISTS selections_json;
ALTER TABLE public.custom_cbl_source_links DROP COLUMN IF EXISTS overlap_decisions_json;

ALTER TABLE public.global_cbl_personal_state_snapshots DROP COLUMN IF EXISTS personal_state_json;
ALTER TABLE public.global_cbl_personal_state_snapshots DROP COLUMN IF EXISTS definition_identity_sequence;

ALTER TABLE public.global_cbl_migration_snapshots DROP COLUMN IF EXISTS snapshot_json;
