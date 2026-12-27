-- #7661: drop the CBL snapshot, receipt and source-link JSON columns.
--
-- The additive moves copied each JSON document into typed tables and the app
-- no longer reads or writes these columns (#7647 replacement snapshots,
-- #7648/#7650 receipts and source links, #7651 global CBL snapshots). The
-- relaxation migration (#7661 step 1, U1798305473) stopped the writers and
-- validated every remaining non-null document against the typed tables.
--
-- This is the contract drop: after a guard that compares every stored
-- document with the document the typed tables rebuild, it removes exactly
-- the listed JSON columns and the copy triggers/functions that read them.
--
--   custom_cbl_replacement_snapshots: before_state_json, after_state_json,
--     response_json, undo_response_json
--   catalog_commit_receipts: response_json
--   cbl_adoption_receipts: response_json
--   custom_cbl_source_links: selections_json, overlap_decisions_json
--   global_cbl_personal_state_snapshots: personal_state_json,
--     definition_identity_sequence
--   global_cbl_migration_snapshots: snapshot_json
--
-- Nothing else changes.

SET LOCAL lock_timeout = '5s';

-- The copy triggers read the JSON columns, so PostgreSQL refuses to drop a
-- column a trigger names. Drop the triggers and their functions first; the
-- typed tables now hold the data and new code never fills the JSON columns.
DROP TRIGGER IF EXISTS tr_global_cbl_personal_state_snapshots_copy
    ON public.global_cbl_personal_state_snapshots;
DROP TRIGGER IF EXISTS tr_global_cbl_migration_snapshots_copy
    ON public.global_cbl_migration_snapshots;
DROP FUNCTION IF EXISTS public.global_cbl_copy_personal_state_snapshot(integer);
DROP FUNCTION IF EXISTS public.global_cbl_copy_migration_snapshot(integer);

-- U1798044842 retired the checkpoint keys but did not rewrite stored documents.
-- An entry can hold `"is_checkpoint": false` or an empty target list. These
-- values carry no data, so the guard ignores them. Other values still count.
CREATE FUNCTION pg_temp.without_retired_keys(entries jsonb) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $strip$
    SELECT CASE WHEN jsonb_typeof(entries) = 'array' THEN (
        SELECT COALESCE(jsonb_agg(
            CASE WHEN x.e -> 'checkpoint_target_issue_ids' = '[]'::jsonb
                 THEN y.e - 'checkpoint_target_issue_ids' ELSE y.e END
            ORDER BY x.ordinal), '[]'::jsonb)
        FROM jsonb_array_elements(entries) WITH ORDINALITY AS x(e, ordinal)
        CROSS JOIN LATERAL (SELECT CASE WHEN x.e -> 'is_checkpoint' = 'false'::jsonb
                                        THEN x.e - 'is_checkpoint' ELSE x.e END) AS y(e)
    ) ELSE entries END
$strip$;

DO $drop_guard$
DECLARE
    bad bigint;
    first_id bigint;
BEGIN
    -- global CBL personal snapshots: typed states and sequences rebuild
    -- personal_state_json and definition_identity_sequence.
    SELECT count(*), min(s.id) INTO bad, first_id
    FROM public.global_cbl_personal_state_snapshots AS s
    WHERE (s.personal_state_json IS NOT NULL
           AND pg_temp.without_retired_keys(s.personal_state_json::jsonb)
               IS DISTINCT FROM pg_temp.without_retired_keys(
                   public.global_cbl_personal_state_json(s.id)::jsonb))
       OR (s.definition_identity_sequence IS NOT NULL
           AND pg_temp.without_retired_keys(s.definition_identity_sequence::jsonb)
               IS DISTINCT FROM pg_temp.without_retired_keys(
                   public.global_cbl_identity_sequence_json(s.id)::jsonb));
    IF bad > 0 THEN
        RAISE EXCEPTION
            '#7661 drop refused: % global CBL personal snapshots hold JSON that differs from the typed tables (first id %)',
            bad, first_id;
    END IF;

    -- global CBL migration snapshots: typed fields and entries rebuild snapshot_json.
    SELECT count(*), min(s.id) INTO bad, first_id
    FROM public.global_cbl_migration_snapshots AS s
    WHERE s.snapshot_json IS NOT NULL
      AND jsonb_set(s.snapshot_json::jsonb, '{entries}',
              pg_temp.without_retired_keys(s.snapshot_json::jsonb -> 'entries'), false)
          IS DISTINCT FROM public.global_cbl_migration_snapshot_json(s.id)::jsonb;
    IF bad > 0 THEN
        RAISE EXCEPTION
            '#7661 drop refused: % global CBL migration snapshots hold JSON that differs from the typed tables (first id %)',
            bad, first_id;
    END IF;

    -- CBL replacement snapshots: typed state/result/undo rows rebuild the
    -- before/after state, response and undo response documents.
    SELECT count(*), min(s.id) INTO bad, first_id
    FROM public.custom_cbl_replacement_snapshots AS s
    CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                               ('after', s.after_state_json)) AS state(side, payload)
    LEFT JOIN public.cbl_replacement_states AS st
        ON st.snapshot_id = s.id AND st.side = state.side
    WHERE state.payload IS NOT NULL
      AND (
          st.snapshot_id IS NULL
       OR (payload ->> 'name') IS DISTINCT FROM st.name
       OR (payload ->> 'description') IS DISTINCT FROM st.description
       OR (payload ->> 'mode') IS DISTINCT FROM st.mode
       OR (payload ->> 'updated_at')::timestamptz IS DISTINCT FROM st.updated_at
       OR pg_temp.without_retired_keys(payload -> 'entries') IS DISTINCT FROM (
           SELECT pg_temp.without_retired_keys(COALESCE(jsonb_agg(jsonb_build_object(
               'issue_id', e.issue_id,
               'position', e.position,
               'series_name', t.title,
               'issue_number', i.issue_number,
               'is_checkpoint', e.is_checkpoint,
               'checkpoint_target_issue_ids', COALESCE((
                   SELECT jsonb_agg(target.issue_id ORDER BY target.issue_id)
                   FROM public.cbl_replacement_state_checkpoint_targets AS target
                   WHERE target.snapshot_id = st.snapshot_id
                     AND target.side = st.side
                     AND target.entry_position = e.position
               ), '[]'::jsonb),
               'gate', e.gate,
               'skipped', e.skipped
           ) ORDER BY e.position), '[]'::jsonb))
           FROM public.cbl_replacement_state_entries AS e
           JOIN public.issues AS i ON i.id = e.issue_id
           JOIN public.threads AS t ON t.id = i.thread_id
           WHERE e.snapshot_id = st.snapshot_id AND e.side = st.side)
       OR payload -> 'overlap_decisions' IS DISTINCT FROM (
           SELECT COALESCE(jsonb_agg(jsonb_build_object(
               'continuing_external_identity_id', d.continuing_external_identity_id,
               'waiting_external_identity_id', d.waiting_external_identity_id
           ) ORDER BY d.continuing_external_identity_id,
                                  d.waiting_external_identity_id), '[]'::jsonb)
           FROM public.cbl_replacement_state_overlap_decisions AS d
           WHERE d.snapshot_id = st.snapshot_id AND d.side = st.side)
      );
    IF bad > 0 THEN
        RAISE EXCEPTION
            '#7661 drop refused: % CBL replacement snapshots hold state JSON that differs from the typed tables (first id %)',
            bad, first_id;
    END IF;

    SELECT count(*), min(s.id) INTO bad, first_id
    FROM public.custom_cbl_replacement_snapshots AS s
    WHERE s.response_json IS NOT NULL
      AND (
          s.response_json -> 'applied_issue_ids' IS DISTINCT FROM (
              SELECT COALESCE(jsonb_agg(r.issue_id ORDER BY r.position), '[]'::jsonb)
              FROM public.cbl_replacement_result_issues AS r
              WHERE r.snapshot_id = s.id AND r.kind = 'applied')
          OR s.response_json -> 'preserved_manual_issue_ids' IS DISTINCT FROM (
              SELECT COALESCE(jsonb_agg(r.issue_id ORDER BY r.position), '[]'::jsonb)
              FROM public.cbl_replacement_result_issues AS r
              WHERE r.snapshot_id = s.id AND r.kind = 'preserved_manual')
      );
    IF bad > 0 THEN
        RAISE EXCEPTION
            '#7661 drop refused: % CBL replacement snapshots hold response JSON that differs from the typed tables (first id %)',
            bad, first_id;
    END IF;

    SELECT count(*), min(s.id) INTO bad, first_id
    FROM public.custom_cbl_replacement_snapshots AS s
    WHERE s.undo_response_json IS NOT NULL
      AND (
          (s.undo_response_json ->> 'updated_at')::timestamptz IS DISTINCT FROM (
              SELECT u.updated_at
              FROM public.cbl_replacement_undo_responses AS u
              WHERE u.snapshot_id = s.id)
          OR s.undo_response_json -> 'restored_issue_ids' IS DISTINCT FROM (
              SELECT COALESCE(jsonb_agg(r.issue_id ORDER BY r.position), '[]'::jsonb)
              FROM public.cbl_replacement_result_issues AS r
              WHERE r.snapshot_id = s.id AND r.kind = 'restored')
      );
    IF bad > 0 THEN
        RAISE EXCEPTION
            '#7661 drop refused: % CBL replacement snapshots hold undo response JSON that differs from the typed tables (first id %)',
            bad, first_id;
    END IF;

    -- catalog commit receipts: the typed receipt series rows are written for
    -- every persisted response; a non-null document with no typed copy would
    -- be lost by the drop.
    SELECT count(*), min(r.id) INTO bad, first_id
    FROM public.catalog_commit_receipts AS r
    WHERE r.response_json IS NOT NULL
      AND NOT EXISTS (
          SELECT 1 FROM public.catalog_commit_receipt_series AS rs
          WHERE rs.receipt_id = r.id);
    IF bad > 0 THEN
        RAISE EXCEPTION
            '#7661 drop refused: % catalog commit receipts hold JSON with no typed copy (first id %)',
            bad, first_id;
    END IF;

    -- CBL adoption receipts: typed positions and overlap decisions are written
    -- for every persisted response; a non-null document with no typed copy
    -- would be lost by the drop.
    SELECT count(*), min(r.id) INTO bad, first_id
    FROM public.cbl_adoption_receipts AS r
    WHERE r.response_json IS NOT NULL
      AND NOT EXISTS (
          SELECT 1 FROM public.cbl_adoption_receipt_positions AS p
          WHERE p.receipt_id = r.id)
      AND NOT EXISTS (
          SELECT 1 FROM public.cbl_adoption_receipt_overlap_decisions AS d
          WHERE d.receipt_id = r.id);
    IF bad > 0 THEN
        RAISE EXCEPTION
            '#7661 drop refused: % CBL adoption receipts hold JSON with no typed copy (first id %)',
            bad, first_id;
    END IF;

    -- CBL source links: typed decision tables rebuild selections_json and
    -- overlap_decisions_json (jsonb equality is key-order insensitive).
    SELECT count(*), min(sl.id) INTO bad, first_id
    FROM public.custom_cbl_source_links AS sl
    WHERE (sl.selections_json IS NOT NULL
           AND sl.selections_json IS DISTINCT FROM (
               SELECT jsonb_build_object(
                   'entry_decisions', COALESCE((
                       SELECT jsonb_object_agg(d.entry_key::text, d.decision)
                       FROM public.cbl_source_link_entry_decisions AS d
                       WHERE d.link_id = sl.id), '{}'::jsonb),
                   'series_decisions', COALESCE((
                       SELECT jsonb_object_agg(d.series_key, d.decision)
                       FROM public.cbl_source_link_series_decisions AS d
                       WHERE d.link_id = sl.id), '{}'::jsonb),
                   'series_overrides', COALESCE((
                       SELECT jsonb_object_agg(d.cbl_position::text, d.decision)
                       FROM public.cbl_source_link_series_overrides AS d
                       WHERE d.link_id = sl.id), '{}'::jsonb),
                   'adopted_issue_ids', COALESCE((
                       SELECT jsonb_agg(d.issue_id ORDER BY d.ordinal)
                       FROM public.cbl_source_link_adopted_issues AS d
                       WHERE d.link_id = sl.id), '[]'::jsonb),
                   'created_artifacts', jsonb_build_object(
                       'issue_ids', COALESCE((
                           SELECT jsonb_agg(d.issue_id ORDER BY d.issue_id)
                           FROM public.cbl_source_link_created_issues AS d
                           WHERE d.link_id = sl.id), '[]'::jsonb),
                       'thread_ids', COALESCE((
                           SELECT jsonb_agg(d.thread_id ORDER BY d.thread_id)
                           FROM public.cbl_source_link_created_threads AS d
                           WHERE d.link_id = sl.id), '[]'::jsonb)
                   )
               )
           ))
       OR (sl.overlap_decisions_json IS NOT NULL
           AND sl.overlap_decisions_json IS DISTINCT FROM (
               SELECT COALESCE(jsonb_agg(
                   jsonb_build_object('overlap_id', d.overlap_id, 'choice', d.choice)
                   ORDER BY d.ordinal
               ), '[]'::jsonb)
               FROM public.cbl_source_link_overlap_decisions AS d
               WHERE d.link_id = sl.id
           ));
    IF bad > 0 THEN
        RAISE EXCEPTION
            '#7661 drop refused: % CBL source links hold JSON that differs from the typed tables (first id %)',
            bad, first_id;
    END IF;
END
$drop_guard$;

ALTER TABLE public.custom_cbl_replacement_snapshots
    DROP COLUMN before_state_json,
    DROP COLUMN after_state_json,
    DROP COLUMN response_json,
    DROP COLUMN undo_response_json;

ALTER TABLE public.catalog_commit_receipts
    DROP COLUMN response_json;

ALTER TABLE public.cbl_adoption_receipts
    DROP COLUMN response_json;

ALTER TABLE public.custom_cbl_source_links
    DROP COLUMN selections_json,
    DROP COLUMN overlap_decisions_json;

ALTER TABLE public.global_cbl_personal_state_snapshots
    DROP COLUMN personal_state_json,
    DROP COLUMN definition_identity_sequence;

ALTER TABLE public.global_cbl_migration_snapshots
    DROP COLUMN snapshot_json;
