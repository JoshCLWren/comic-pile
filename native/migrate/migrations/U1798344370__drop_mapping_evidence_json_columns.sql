-- #7658 step 2 of 2: drop the five retired mapping evidence JSON columns.
--
-- Step 1 (#8084, live since 2026-12-26, plus #8092) stopped every app and test
-- read and write of these columns, and
-- scripts/check_no_legacy_json_column_refs.py blocks new references:
--   issue_external_identity_mappings.evidence_json
--   global_comicvine_issue_mappings.evidence_json
--   global_comicvine_mapping_conflicts.evidence_json
--   global_comicvine_series_mappings.evidence_json
--   global_cbl_definition_unresolved_references.evidence_json
--
-- Guard (owner rule for every drop): compare every stored document's values
-- against the document rebuilt from the typed mapping_evidence tables and
-- mapping_conflict_facts, not counts or parent row existence. The only allowed
-- differences are the documented typed normalizations: digit string ids become
-- numbers, numbers/booleans in text columns become text, dates become
-- YYYY-MM-DD, `method` merges into `match_method`, and empty confirmation
-- arrays normalize to no rows. Repair notes, dangling ids, unparsed values and
-- whole non-object documents are preserved verbatim. Any missing typed copy or
-- differing value stops the migration and drops nothing.
--
-- The five dual-write triggers and their functions read these columns, and
-- PostgreSQL does not drop a column that a trigger names. They are removed
-- before the columns. Nothing else changes.
SET LOCAL lock_timeout = '5s';

-- Canonicalizes one evidence document into the typed representation so the
-- guard compares values rather than spelling. Exists only for this guard.
CREATE FUNCTION pg_temp.mapping_evidence_drop_canonical(p_doc JSONB) RETURNS JSONB
LANGUAGE plpgsql IMMUTABLE AS $canonical$
DECLARE
    doc JSONB := p_doc;
    entry RECORD;
    expected_key TEXT;
    kind TEXT;
    parsed TEXT;
    canonical_value JSONB;
    result JSONB := '{}'::JSONB;
BEGIN
    IF jsonb_typeof(doc) IS DISTINCT FROM 'object' THEN
        RETURN doc;
    END IF;

    IF doc -> 'confirmed_issue_mapping_ids' = '[]'::JSONB THEN
        doc := doc - 'confirmed_issue_mapping_ids'::TEXT;
    END IF;
    IF doc -> 'confirmed_series_mapping_ids' = '[]'::JSONB THEN
        doc := doc - 'confirmed_series_mapping_ids'::TEXT;
    END IF;

    FOR entry IN SELECT key, value FROM jsonb_each(doc) LOOP
        expected_key := entry.key;
        canonical_value := entry.value;

        IF entry.key = 'method'
           AND NOT (
               public.mapping_evidence_parse('text', doc -> 'match_method') IS NOT NULL
               AND public.mapping_evidence_parse('text', doc -> 'match_method')
                   <> public.mapping_evidence_parse('text', entry.value)
           ) THEN
            expected_key := 'match_method';
        END IF;

        IF expected_key IN ('user_id', 'personal_mapping_id')
           AND jsonb_typeof(entry.value) IN ('number', 'string')
           AND public.mapping_evidence_parse('int', entry.value) IS NOT NULL THEN
            canonical_value :=
                to_jsonb(public.mapping_evidence_parse('int', entry.value)::INTEGER);
        ELSIF expected_key IN ('confirmed_issue_mapping_ids', 'confirmed_series_mapping_ids')
              AND jsonb_typeof(entry.value) = 'array'
              AND NOT EXISTS (
                  SELECT 1
                  FROM jsonb_array_elements(entry.value) AS item(value)
                  WHERE jsonb_typeof(item.value) NOT IN ('number', 'string')
                     OR NOT pg_input_is_valid(item.value #>> '{}', 'integer')
              ) THEN
            SELECT jsonb_agg((item.value #>> '{}')::INTEGER ORDER BY item.ordinality)
            INTO canonical_value
            FROM jsonb_array_elements(entry.value)
                 WITH ORDINALITY AS item(value, ordinality);
        ELSIF entry.key ~ '^(repair|precedence_)'
           OR jsonb_typeof(entry.value) = 'null' THEN
            NULL; -- kept verbatim
        ELSE
            kind := COALESCE(
                public.mapping_evidence_key_kind(expected_key),
                CASE WHEN expected_key IN ('edition_key', 'external_id', 'status')
                     THEN 'text' END
            );
            IF kind IS NOT NULL
               AND jsonb_typeof(entry.value) IN ('string', 'number', 'boolean') THEN
                parsed := public.mapping_evidence_parse(kind, entry.value);
                IF parsed IS NOT NULL THEN
                    canonical_value := CASE kind
                        WHEN 'text' THEN to_jsonb(parsed)
                        WHEN 'bigint' THEN to_jsonb(parsed::BIGINT)
                        WHEN 'int' THEN to_jsonb(parsed::INTEGER)
                        WHEN 'numeric' THEN to_jsonb(parsed::NUMERIC)
                        WHEN 'bool' THEN to_jsonb(parsed::BOOLEAN)
                        ELSE to_jsonb(parsed)
                    END;
                END IF;
            END IF;
        END IF;

        result := result || jsonb_build_object(expected_key, canonical_value);
    END LOOP;
    RETURN result;
END
$canonical$;

DO $drop_mapping_evidence_guard$
DECLARE
    bad bigint;
    first_id integer;
BEGIN
    SELECT count(*), min(m.id) INTO bad, first_id
    FROM public.issue_external_identity_mappings m
    LEFT JOIN public.mapping_evidence e ON e.issue_identity_mapping_id = m.id
    WHERE pg_temp.mapping_evidence_drop_canonical(m.evidence_json::JSONB)
          IS DISTINCT FROM pg_temp.mapping_evidence_drop_canonical(
              public.mapping_evidence_as_json(e.id));
    IF bad > 0 THEN
        RAISE EXCEPTION '#7658 drop refused: % issue_external_identity_mappings rows have evidence_json that differs from the typed copy (first id %)',
            bad, first_id;
    END IF;

    SELECT count(*), min(m.id) INTO bad, first_id
    FROM public.global_comicvine_issue_mappings m
    LEFT JOIN public.mapping_evidence e ON e.global_issue_mapping_id = m.id
    WHERE pg_temp.mapping_evidence_drop_canonical(m.evidence_json::JSONB)
          IS DISTINCT FROM pg_temp.mapping_evidence_drop_canonical(
              public.mapping_evidence_as_json(e.id));
    IF bad > 0 THEN
        RAISE EXCEPTION '#7658 drop refused: % global_comicvine_issue_mappings rows have evidence_json that differs from the typed copy (first id %)',
            bad, first_id;
    END IF;

    SELECT count(*), min(m.id) INTO bad, first_id
    FROM public.global_comicvine_series_mappings m
    LEFT JOIN public.mapping_evidence e ON e.global_series_mapping_id = m.id
    WHERE pg_temp.mapping_evidence_drop_canonical(m.evidence_json::JSONB)
          IS DISTINCT FROM pg_temp.mapping_evidence_drop_canonical(
              public.mapping_evidence_as_json(e.id));
    IF bad > 0 THEN
        RAISE EXCEPTION '#7658 drop refused: % global_comicvine_series_mappings rows have evidence_json that differs from the typed copy (first id %)',
            bad, first_id;
    END IF;

    SELECT count(*), min(r.id) INTO bad, first_id
    FROM public.global_cbl_definition_unresolved_references r
    LEFT JOIN public.mapping_evidence e ON e.unresolved_reference_id = r.id
    WHERE r.evidence_json IS NOT NULL
      AND r.evidence_json::jsonb <> '{}'::jsonb
      AND pg_temp.mapping_evidence_drop_canonical(r.evidence_json::JSONB)
          IS DISTINCT FROM pg_temp.mapping_evidence_drop_canonical(
              public.mapping_evidence_as_json(e.id));
    IF bad > 0 THEN
        RAISE EXCEPTION '#7658 drop refused: % global_cbl_definition_unresolved_references rows have evidence_json that differs from the typed copy (first id %)',
            bad, first_id;
    END IF;

    SELECT count(*), min(c.id) INTO bad, first_id
    FROM public.global_comicvine_mapping_conflicts c
    WHERE pg_temp.mapping_evidence_drop_canonical(c.evidence_json::JSONB)
          IS DISTINCT FROM pg_temp.mapping_evidence_drop_canonical(
              public.global_comicvine_mapping_conflict_evidence_json(c.id));
    IF bad > 0 THEN
        RAISE EXCEPTION '#7658 drop refused: % global_comicvine_mapping_conflicts rows have evidence_json that differs from the typed copy (first id %)',
            bad, first_id;
    END IF;
END
$drop_mapping_evidence_guard$;

DROP FUNCTION pg_temp.mapping_evidence_drop_canonical(JSONB);

DROP TRIGGER tr_issue_identity_mappings_evidence
    ON public.issue_external_identity_mappings;
DROP FUNCTION public.mapping_evidence_issue_mapping_trigger();
DROP TRIGGER tr_global_comicvine_issue_mappings_evidence
    ON public.global_comicvine_issue_mappings;
DROP FUNCTION public.mapping_evidence_global_issue_mapping_trigger();
DROP TRIGGER tr_global_comicvine_mapping_conflicts_evidence
    ON public.global_comicvine_mapping_conflicts;
DROP FUNCTION public.mapping_evidence_mapping_conflict_trigger();
DROP TRIGGER tr_global_comicvine_series_mappings_evidence
    ON public.global_comicvine_series_mappings;
DROP FUNCTION public.mapping_evidence_global_series_mapping_trigger();
DROP TRIGGER tr_global_cbl_definition_unresolved_references_evidence
    ON public.global_cbl_definition_unresolved_references;
DROP FUNCTION public.mapping_evidence_unresolved_reference_trigger();

ALTER TABLE public.issue_external_identity_mappings DROP COLUMN evidence_json;
ALTER TABLE public.global_comicvine_issue_mappings DROP COLUMN evidence_json;
ALTER TABLE public.global_comicvine_mapping_conflicts DROP COLUMN evidence_json;
ALTER TABLE public.global_comicvine_series_mappings DROP COLUMN evidence_json;
ALTER TABLE public.global_cbl_definition_unresolved_references
    DROP COLUMN evidence_json;
