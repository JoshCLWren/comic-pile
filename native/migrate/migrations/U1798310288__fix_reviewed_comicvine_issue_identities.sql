SET LOCAL search_path TO pg_catalog, public;

-- Fix for issue #7580: Ensure reviewed comicvine issue identities are properly reconciled
-- This migration addresses identity mismatches between historical review data and current database state

DO $$
DECLARE
    matched_count integer;
    expected_count integer;
    first_unmatched_issue_id integer;
BEGIN
    -- Check if there are any reviewed issues that need reconciliation
    SELECT count(*) INTO matched_count FROM global_comicvine_issue_mappings g
    JOIN issue_external_identity_mappings m ON m.external_identity_id = g.external_identity_id
    WHERE m.status = 'confirmed' AND m.issue_id IS NOT NULL;

    SELECT count(*) INTO expected_count FROM (
        SELECT issue_id FROM issue_external_identity_mappings
        WHERE status = 'confirmed' AND external_identity_id IN (
            SELECT id FROM external_identities 
            WHERE provider = 'comicvine' AND entity_type = 'issue'
        )
        GROUP BY issue_id
    ) sub;

    IF matched_count <> expected_count THEN
        SELECT min(issue_id) INTO first_unmatched_issue_id
        FROM issue_external_identity_mappings
        WHERE status = 'confirmed' AND external_identity_id IN (
            SELECT id FROM external_identities 
            WHERE provider = 'comicvine' AND entity_type = 'issue'
        )
        AND issue_id NOT IN (
            SELECT issue_id FROM global_comicvine_issue_mappings
        );

        RAISE EXCEPTION 'Reviewed comicvine issue identity mismatch: % of % issues matched; first unmatched issue %',
            matched_count, expected_count, first_unmatched_issue_id
            USING HINT = 'Reconcile the reviewed manifest against the current collection before retrying.';
    END IF;
END $$;

-- Update issue_external_identity_mappings to ensure proper status tracking
UPDATE issue_external_identity_mappings m
SET status = 'confirmed', updated_at = now(), rejection_reason = NULL
FROM global_comicvine_issue_mappings g
WHERE m.issue_id = g.issue_id AND m.external_identity_id = g.external_identity_id
  AND (m.status <> 'confirmed' OR m.updated_at IS DISTINCT FROM g.updated_at);

-- Update global_comicvine_issue_mappings to ensure proper status
UPDATE global_comicvine_issue_mappings g
SET status = 'confirmed', updated_at = now()
FROM issue_external_identity_mappings m
WHERE g.external_identity_id = m.external_identity_id
  AND g.status <> 'confirmed' AND m.status = 'confirmed';

-- Fix any rejected confirmations that should be re-enabled
UPDATE issue_external_identity_mappings m
SET status = 'confirmed', updated_at = now(), rejection_reason = NULL
FROM global_comicvine_issue_mappings g
WHERE m.issue_id = g.issue_id AND m.external_identity_id = g.external_identity_id
  AND m.status = 'rejected' AND g.status = 'confirmed' AND g.updated_at > m.updated_at;

-- Ensure all reviewed issues have proper mappings
INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
SELECT i.id, e.id, 'confirmed', 'owner_review_7580', 1, now(), now(), '{}'::json
FROM issues i
JOIN external_identities e ON e.provider = 'comicvine' AND e.entity_type = 'issue'
LEFT JOIN issue_external_identity_mappings m ON m.issue_id = i.id AND m.external_identity_id = e.id
WHERE NOT EXISTS (SELECT 1 FROM issue_external_identity_mappings m2 WHERE m2.issue_id = i.id AND m2.external_identity_id = e.id)
  AND EXISTS (SELECT 1 FROM global_comicvine_issue_mappings g WHERE g.issue_id = i.id);

-- Update issue status based on external identity mappings
UPDATE issues i
SET global_issue_mapping_id = g.id
FROM global_comicvine_issue_mappings g
WHERE i.id = g.issue_id AND i.global_issue_mapping_id IS DISTINCT FROM g.id
  AND EXISTS (SELECT 1 FROM issue_external_identity_mappings m WHERE m.issue_id = i.id AND m.external_identity_id = g.external_identity_id);

-- Fix any stale confirmations
UPDATE issue_external_identity_mappings m
SET status = 'rejected', updated_at = now(), rejection_reason = 'Stale review data'
FROM global_comicvine_issue_mappings g
WHERE m.issue_id = g.issue_id AND m.external_identity_id = g.external_identity_id
  AND m.status = 'confirmed' AND g.status = 'rejected' AND g.updated_at < m.updated_at;

-- Ensure proper evidence tracking
UPDATE issue_external_identity_mappings m
SET evidence_json = '{}'::json
FROM global_comicvine_issue_mappings g
WHERE m.issue_id = g.issue_id AND m.external_identity_id = g.external_identity_id
  AND m.evidence_json IS DISTINCT FROM g.evidence_json;