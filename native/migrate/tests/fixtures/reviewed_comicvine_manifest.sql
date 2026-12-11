-- Seed the remaining reviewed cases from the exact manifest, alongside the
-- focused Authority fixture. Provider metadata is synthetic, not a live fetch.
INSERT INTO threads(id,user_id,title,format,issues_remaining,queue_position,status,total_issues)
SELECT DISTINCT thread_id,1,'Reviewed fixture ' || thread_id,'Comic',1,thread_id,'active',1
FROM cv_reviewed ON CONFLICT (id) DO NOTHING;

INSERT INTO issues(id,thread_id,issue_number,status,position,created_at)
SELECT issue_id,thread_id,label::text,'unread',issue_id,now()
FROM cv_reviewed WHERE NOT EXISTS (SELECT FROM issues WHERE id = issue_id);

WITH provider_ids(entity_type,external_id,metadata_json) AS (
    SELECT 'series',volume::text,'{}'::jsonb FROM cv_reviewed
    UNION
    SELECT 'issue',target::text,jsonb_build_object('volume_id', volume, 'issue_number', label::text)
    FROM cv_reviewed
    UNION
    SELECT 'issue',source_id::text,'{}'::jsonb
    FROM cv_reviewed CROSS JOIN LATERAL (VALUES (prior_claim),(prior_link)) ids(source_id)
    WHERE source_id IS NOT NULL AND NOT EXISTS (SELECT FROM cv_reviewed r WHERE r.target = source_id)
)
INSERT INTO external_identities(id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
SELECT 20000 + row_number() OVER (ORDER BY entity_type,external_id),
    'comicvine',entity_type,external_id,metadata_json::json,now(),now()
FROM provider_ids ON CONFLICT (provider,entity_type,external_id) DO NOTHING;

INSERT INTO issue_external_identity_mappings(issue_id,external_identity_id,status,created_at,updated_at,evidence_json)
SELECT r.issue_id,e.id,'confirmed',now(),now(),'{}'
FROM cv_reviewed r JOIN external_identities e
 ON e.provider = 'comicvine' AND e.entity_type = 'issue' AND e.external_id = r.prior_claim::text
ON CONFLICT (issue_id,external_identity_id) DO NOTHING;

INSERT INTO global_comicvine_issue_mappings
    (identity_key,external_identity_id,edition_key,publisher_key,volume_key,issue_number_key)
SELECT DISTINCT 'identity:comicvine:issue:' || e.external_id,e.id,
    'fixture:' || e.external_id,'fixture','fixture','fixture'
FROM cv_reviewed r JOIN external_identities e
 ON e.provider = 'comicvine' AND e.entity_type = 'issue' AND e.external_id = r.prior_link::text
ON CONFLICT (external_identity_id) DO NOTHING;

UPDATE issues i SET global_issue_mapping_id = g.id
FROM cv_reviewed r JOIN global_comicvine_issue_mappings g
 ON g.identity_key = 'identity:comicvine:issue:' || r.prior_link
WHERE i.id = r.issue_id;
