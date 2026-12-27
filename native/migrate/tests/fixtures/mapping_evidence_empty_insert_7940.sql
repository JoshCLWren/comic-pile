-- Synthetic mappings: an empty insert, a populated insert and a later clear.
-- Since #7658 dropped the legacy evidence_json column, writers store evidence
-- through the typed sync function (the same path #8084 uses in app code).
INSERT INTO users (id, username, email, password_hash, created_at)
VALUES (79401, 'evidence-7940', 'evidence-7940@example.test', 'x', NOW());
INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, total_issues)
VALUES (79401, 79401, 'Evidence 7940', 'Comic', 2, 1, 'active', 2);
INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
VALUES (79401, 79401, '1', 'unread', 1, NOW()),
       (79402, 79401, '2', 'unread', 2, NOW());
INSERT INTO external_identities
  (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
VALUES (679401, 'comicvine', 'issue', '4000-679401', '{}'::json, NOW(), NOW()),
       (679402, 'comicvine', 'issue', '4000-679402', '{}'::json, NOW(), NOW());

INSERT INTO issue_external_identity_mappings
    (id, issue_id, external_identity_id, status, evidence_source, created_at, updated_at)
VALUES (79401, 79401, 679401, 'confirmed', 'cbl_adoption_commit', NOW(), NOW()),
       (79402, 79402, 679402, 'confirmed', 'test', NOW(), NOW());

SELECT public.mapping_evidence_sync_issue_mapping(79401, '{}'::jsonb);
SELECT public.mapping_evidence_sync_issue_mapping(
    79402, '{"source":"fixture","custom_7940":"keep"}'::jsonb);

DO $$
DECLARE
    blank_id BIGINT;
    populated_id BIGINT;
BEGIN
    SELECT id INTO STRICT blank_id FROM mapping_evidence WHERE issue_identity_mapping_id = 79401;
    SELECT id INTO STRICT populated_id FROM mapping_evidence WHERE issue_identity_mapping_id = 79402;
    IF mapping_evidence_as_json(blank_id) IS DISTINCT FROM '{}'::JSONB THEN
        RAISE EXCEPTION 'empty initial mapping must have one typed empty evidence row';
    END IF;
    IF mapping_evidence_as_json(populated_id) IS DISTINCT FROM
       '{"source":"fixture","custom_7940":"keep"}'::JSONB THEN
        RAISE EXCEPTION 'nonempty mapping lost typed or unparsed evidence';
    END IF;
    IF EXISTS (SELECT 1 FROM mapping_evidence_repairs WHERE evidence_id = blank_id)
       OR EXISTS (SELECT 1 FROM mapping_evidence_confirmations WHERE evidence_id = blank_id)
       OR EXISTS (SELECT 1 FROM mapping_evidence_series_confirmations WHERE evidence_id = blank_id) THEN
        RAISE EXCEPTION 'blank evidence has unexpected children';
    END IF;

    -- A previously blank row can receive evidence; clearing must still
    -- remove the old typed fields/children without replacing its row id.
    PERFORM public.mapping_evidence_sync_issue_mapping(
        79401, '{"source":"later","custom_7940":"new"}'::jsonb);
    IF mapping_evidence_as_json(blank_id) IS DISTINCT FROM
       '{"source":"later","custom_7940":"new"}'::JSONB THEN
        RAISE EXCEPTION 'adding evidence to a previously blank mapping lost information';
    END IF;
    PERFORM public.mapping_evidence_sync_issue_mapping(79401, '{}'::jsonb);
    PERFORM public.mapping_evidence_sync_issue_mapping(79402, '{}'::jsonb);
    IF mapping_evidence_as_json(blank_id) IS DISTINCT FROM '{}'::JSONB
       OR mapping_evidence_as_json(populated_id) IS DISTINCT FROM '{}'::JSONB
       OR EXISTS (SELECT 1 FROM mapping_evidence_repairs WHERE evidence_id IN (blank_id, populated_id)) THEN
        RAISE EXCEPTION 'empty update did not clear previously populated evidence in place';
    END IF;
END
$$;
