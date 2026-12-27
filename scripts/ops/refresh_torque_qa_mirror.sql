-- Authorized Torque QA-only reading mirror from user ID 1.
-- 2026-10-26: Owner authorized replacement. Preserve users/auth and source user rows.
-- This is a single atomic transaction, and must not be run statement-by-statement.
-- Historic QA events/snapshots are intentionally cleared, not copied, so
-- interactive tests start with a clean QA session. Muse remains disabled.
-- Clone IDs use a fixed +10000000 offset, allowing deterministic source-to-QA test mappings.
-- NEXT_STATEMENT
LOCK TABLE threads, issues, dependencies, custom_cbl_lists, custom_cbl_entries, custom_cbl_overlap_decisions, custom_cbl_source_links, thread_release_follows, events, snapshots, thread_external_series_mappings, issue_external_identity_mappings, mapping_evidence, mapping_evidence_repairs, mapping_evidence_confirmations, mapping_evidence_series_confirmations, dependency_groups, dependency_group_memberships, collection_exclusions, reading_orders, reading_order_items, tags, tag_assignments, cbl_adoption_receipts, catalog_commit_receipts, taste_signals IN SHARE ROW EXCLUSIVE MODE
-- NEXT_STATEMENT
SELECT pg_advisory_xact_lock(23199)
-- NEXT_STATEMENT
DO $guard$ BEGIN
 IF (SELECT username FROM users WHERE id=1) IS DISTINCT FROM 'Josh' OR (SELECT username FROM users WHERE id=23199) IS DISTINCT FROM 'torque' THEN RAISE EXCEPTION 'unexpected source/target accounts'; END IF;
 IF (SELECT count(*) FROM threads WHERE user_id=1) < 800 THEN RAISE EXCEPTION 'source library incomplete'; END IF;
 IF EXISTS (SELECT 1 FROM dependencies d JOIN issues a ON a.id=d.source_issue_id JOIN threads ta ON ta.id=a.thread_id JOIN issues b ON b.id=d.target_issue_id JOIN threads tb ON tb.id=b.thread_id WHERE (ta.user_id=23199 AND tb.user_id<>23199) OR (tb.user_id=23199 AND ta.user_id<>23199)) THEN RAISE EXCEPTION 'QA dependency crosses reader accounts'; END IF;
 IF EXISTS(SELECT 1 FROM events e WHERE e.user_id IS NOT NULL AND e.user_id<>23199 AND (e.thread_id IN (SELECT id FROM threads WHERE user_id=23199) OR e.selected_thread_id IN (SELECT id FROM threads WHERE user_id=23199) OR e.issue_id IN (SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199))) THEN RAISE EXCEPTION 'foreign session references QA library'; END IF;
 IF EXISTS(SELECT 1 FROM tag_assignments a JOIN tags owner_tag ON owner_tag.id=a.tag_id WHERE owner_tag.owner_user_id IS DISTINCT FROM 23199 AND ((a.target_type IN ('thread','series') AND a.target_id IN (SELECT id FROM threads WHERE user_id=23199)) OR (a.target_type='issue' AND a.target_id IN (SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199)))) THEN RAISE EXCEPTION 'other reader owns tag assignment to QA records'; END IF;
 END $guard$
-- NEXT_STATEMENT
DO $purge$ BEGIN
 IF to_regprocedure('public.account_purge_active()') IS NULL OR to_regclass('public.account_purges') IS NULL THEN
  RAISE EXCEPTION 'sanctioned account-purge path is absent';
 END IF;
END $purge$
-- NEXT_STATEMENT
INSERT INTO public.account_purges (reason) VALUES ('torque-qa-mirror-refresh')
-- NEXT_STATEMENT
SELECT set_config('comic_pile.account_purge', 'on', true)
-- NEXT_STATEMENT
DELETE FROM snapshots WHERE user_id=23199
-- NEXT_STATEMENT
DELETE FROM events WHERE user_id=23199 OR thread_id IN (SELECT id FROM threads WHERE user_id=23199) OR selected_thread_id IN (SELECT id FROM threads WHERE user_id=23199) OR issue_id IN (SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199)
-- NEXT_STATEMENT
DELETE FROM catalog_commit_receipts WHERE user_id=23199
-- NEXT_STATEMENT
DELETE FROM taste_signals WHERE user_id=23199
-- NEXT_STATEMENT
DELETE FROM reading_order_items WHERE reading_order_id IN (SELECT id FROM reading_orders WHERE user_id=23199)
-- NEXT_STATEMENT
DELETE FROM reading_orders WHERE user_id=23199
-- NEXT_STATEMENT
DELETE FROM dependency_groups WHERE user_id=23199
-- NEXT_STATEMENT
DELETE FROM custom_cbl_source_links WHERE user_id=23199
-- NEXT_STATEMENT
DELETE FROM custom_cbl_overlap_decisions WHERE user_id=23199
-- NEXT_STATEMENT
DELETE FROM cbl_adoption_receipts WHERE user_id=23199
-- NEXT_STATEMENT
DELETE FROM custom_cbl_lists WHERE user_id=23199
-- NEXT_STATEMENT
DELETE FROM collection_exclusions WHERE user_id=23199
-- NEXT_STATEMENT
DELETE FROM tag_assignments WHERE tag_id IN (SELECT id FROM tags WHERE owner_user_id=23199) OR (target_type IN ('thread','series') AND target_id IN (SELECT id FROM threads WHERE user_id=23199)) OR (target_type='issue' AND target_id IN (SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199))
-- NEXT_STATEMENT
DELETE FROM tags WHERE owner_user_id=23199
-- NEXT_STATEMENT
DELETE FROM dependencies WHERE source_issue_id IN (SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199) OR target_issue_id IN (SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199)
-- NEXT_STATEMENT
DELETE FROM threads WHERE user_id=23199
-- NEXT_STATEMENT
DO $coll$ DECLARE tab text; occupied bigint; BEGIN
 FOREACH tab IN ARRAY ARRAY['threads','issues','dependencies','custom_cbl_lists','custom_cbl_entries','thread_release_follows','collection_exclusions','thread_external_series_mappings','issue_external_identity_mappings','dependency_groups','dependency_group_memberships','reading_orders','reading_order_items','tags','tag_assignments','custom_cbl_source_links','custom_cbl_overlap_decisions','cbl_adoption_receipts'] LOOP
 EXECUTE format('SELECT count(*) FROM %I WHERE id >= 10000000',tab) INTO occupied;
 IF occupied > 0 THEN RAISE EXCEPTION 'fixed QA offset overlaps existing IDs in %',tab; END IF;
 END LOOP; END $coll$
-- NEXT_STATEMENT
CREATE FUNCTION pg_temp.qa_rewrite_json(doc jsonb) RETURNS jsonb LANGUAGE plpgsql AS $rewrite$
DECLARE k text; v jsonb; outval jsonb; child jsonb; old_id bigint; raw text;
BEGIN
 IF doc IS NULL THEN RETURN NULL; END IF;
 IF jsonb_typeof(doc)='array' THEN
  outval='[]'::jsonb;
  FOR child IN SELECT value FROM jsonb_array_elements(doc) LOOP outval=outval||jsonb_build_array(pg_temp.qa_rewrite_json(child)); END LOOP;
  RETURN outval;
 ELSIF jsonb_typeof(doc)='object' THEN
  outval='{}'::jsonb;
  FOR k,v IN SELECT key,value FROM jsonb_each(doc) LOOP
   IF jsonb_typeof(v)='number' AND (k IN ('issue_id','checkpoint_issue_id','source_issue_id','target_issue_id','checkpoint_target_ref_id') OR (k='ref_id' AND doc->>'node_type' IN ('issue','crossover')) OR (k='id' AND doc->>'type' IN ('issue','crossover'))) THEN
    old_id=(v#>>'{}')::bigint;
    IF EXISTS(SELECT 1 FROM issues i JOIN threads t ON t.id=i.thread_id WHERE i.id=old_id AND t.user_id=1) THEN v=to_jsonb(old_id+10000000); END IF;
   ELSIF jsonb_typeof(v)='number' AND (k IN ('thread_id','pending_thread_id') OR (k='ref_id' AND doc->>'node_type' IN ('thread','series'))) THEN
    old_id=(v#>>'{}')::bigint;
    IF EXISTS(SELECT 1 FROM threads WHERE id=old_id AND user_id=1) THEN v=to_jsonb(old_id+10000000); END IF;
   ELSIF jsonb_typeof(v)='number' AND k='custom_cbl_list_id' THEN
    old_id=(v#>>'{}')::bigint;
    IF EXISTS(SELECT 1 FROM custom_cbl_lists WHERE id=old_id AND user_id=1) THEN v=to_jsonb(old_id+10000000); END IF;
   ELSIF k='id' AND jsonb_typeof(v)='string' AND doc->>'type' IN ('issue','crossover') AND (v#>>'{}')~'^[0-9]+$' THEN
    old_id=(v#>>'{}')::bigint;
    IF EXISTS(SELECT 1 FROM issues i JOIN threads t ON t.id=i.thread_id WHERE i.id=old_id AND t.user_id=1) THEN v=to_jsonb((old_id+10000000)::text); END IF;
   ELSIF k IN ('checkpoint_target_ref_ids','checkpoint_target_issue_ids') AND jsonb_typeof(v)='array' THEN
    v=(SELECT coalesce(jsonb_agg(
       CASE WHEN jsonb_typeof(x.value)='number'
         AND EXISTS(SELECT 1 FROM issues i JOIN threads t ON t.id=i.thread_id WHERE i.id=(x.value#>>'{}')::bigint AND t.user_id=1)
         THEN to_jsonb((x.value#>>'{}')::bigint+10000000) ELSE x.value END
       ORDER BY x.ordinality),'[]'::jsonb)
       FROM jsonb_array_elements(v) WITH ORDINALITY AS x(value,ordinality));
   ELSE v=pg_temp.qa_rewrite_json(v); END IF;
   outval=outval||jsonb_build_object(k,v);
  END LOOP;
  RETURN outval;
 ELSIF jsonb_typeof(doc)='string' THEN
  raw=doc#>>'{}';
  IF raw~'^custom-cbl:[0-9]+$' THEN
   old_id=substring(raw from 12)::bigint;
   IF EXISTS(SELECT 1 FROM custom_cbl_lists WHERE id=old_id AND user_id=1) THEN RETURN to_jsonb('custom-cbl:'||(old_id+10000000)::text); END IF;
  END IF;
 END IF;
 RETURN doc;
END $rewrite$
-- NEXT_STATEMENT
INSERT INTO threads (id,title,format,issues_remaining,queue_position,status,last_rating,last_activity_at,created_at,user_id,notes,is_test,is_blocked,total_issues,next_unread_issue_id,reading_progress,catalog_series_id,queue_order_key,queue_position_is_manual) SELECT id+10000000,title,format,issues_remaining,queue_position,status,last_rating,last_activity_at,created_at,23199,notes,is_test,is_blocked,total_issues,NULL,reading_progress,catalog_series_id,queue_order_key,queue_position_is_manual FROM threads WHERE user_id=1
-- NEXT_STATEMENT
INSERT INTO thread_manual_credits (thread_id,name,role,person_comicvine_id,"position") SELECT mc.thread_id+10000000,mc.name,mc.role,mc.person_comicvine_id,mc."position" FROM thread_manual_credits mc JOIN threads t ON t.id=mc.thread_id WHERE t.user_id=1
-- NEXT_STATEMENT
INSERT INTO issues (id,thread_id,issue_number,status,read_at,created_at,position,catalog_issue_id) SELECT i.id+10000000,i.thread_id+10000000,i.issue_number,i.status,i.read_at,i.created_at,i.position,i.catalog_issue_id FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=1
-- NEXT_STATEMENT
UPDATE threads q SET next_unread_issue_id=s.next_unread_issue_id+10000000 FROM threads s WHERE s.user_id=1 AND q.id=s.id+10000000 AND s.next_unread_issue_id IS NOT NULL
-- NEXT_STATEMENT
INSERT INTO dependencies (id,source_issue_id,target_issue_id,created_at,note,origin,classification,provenance) SELECT d.id+10000000,d.source_issue_id+10000000,d.target_issue_id+10000000,d.created_at,d.note,d.origin,d.classification,d.provenance FROM dependencies d JOIN issues i ON i.id=d.source_issue_id JOIN threads t ON t.id=i.thread_id JOIN issues j ON j.id=d.target_issue_id JOIN threads z ON z.id=j.thread_id WHERE t.user_id=1 AND z.user_id=1
-- NEXT_STATEMENT
INSERT INTO thread_external_series_mappings (id,thread_id,external_identity_id,status,evidence_source,confidence,created_at,updated_at) SELECT m.id+10000000,m.thread_id+10000000,m.external_identity_id,m.status,m.evidence_source,m.confidence,m.created_at,m.updated_at FROM thread_external_series_mappings m JOIN threads t ON t.id=m.thread_id WHERE t.user_id=1
-- NEXT_STATEMENT
INSERT INTO issue_external_identity_mappings (id,issue_id,external_identity_id,status,evidence_source,confidence,created_at,updated_at,rejection_reason) SELECT m.id+10000000,m.issue_id+10000000,m.external_identity_id,m.status,m.evidence_source,m.confidence,m.created_at,m.updated_at,m.rejection_reason FROM issue_external_identity_mappings m JOIN issues i ON i.id=m.issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=1
-- NEXT_STATEMENT
SELECT count(public.mapping_evidence_sync_issue_mapping(m.id+10000000,public.mapping_evidence_as_json(me.id))) FROM issue_external_identity_mappings m JOIN mapping_evidence me ON me.issue_identity_mapping_id=m.id JOIN issues i ON i.id=m.issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=1
-- NEXT_STATEMENT
INSERT INTO custom_cbl_lists (id,user_id,name,description,created_at,updated_at,mode,overlap_decisions_updated_at) SELECT id+10000000,23199,name,description,created_at,updated_at,mode,overlap_decisions_updated_at FROM custom_cbl_lists WHERE user_id=1
-- NEXT_STATEMENT
INSERT INTO custom_cbl_entries (id,list_id,issue_id,position,created_at,is_checkpoint,checkpoint_target_issue_ids,gate,skipped) SELECT e.id+10000000,e.list_id+10000000,e.issue_id+10000000,e.position,e.created_at,e.is_checkpoint,(SELECT coalesce(json_agg((x.value)::bigint+10000000 ORDER BY x.ordinality),'[]'::json) FROM json_array_elements_text(e.checkpoint_target_issue_ids::json) WITH ORDINALITY AS x(value,ordinality)),e.gate,e.skipped FROM custom_cbl_entries e JOIN custom_cbl_lists l ON l.id=e.list_id WHERE l.user_id=1
-- NEXT_STATEMENT
INSERT INTO custom_cbl_overlap_decisions (id,user_id,list_id,continuing_external_identity_id,waiting_external_identity_id,created_at,updated_at) SELECT id+10000000,23199,list_id+10000000,continuing_external_identity_id,waiting_external_identity_id,created_at,updated_at FROM custom_cbl_overlap_decisions WHERE user_id=1
-- NEXT_STATEMENT
INSERT INTO custom_cbl_source_links (id,user_id,cbl_source_list_id,custom_cbl_list_id,source_revision_sha,source_content_hash,created_at,updated_at) SELECT id+10000000,23199,cbl_source_list_id,custom_cbl_list_id+10000000,source_revision_sha,source_content_hash,created_at,updated_at FROM custom_cbl_source_links WHERE user_id=1
-- NEXT_STATEMENT
INSERT INTO collection_exclusions (id,user_id,provider,external_volume_id,thread_id,issue_id,created_at) SELECT id+10000000,23199,provider,external_volume_id,CASE WHEN thread_id IS NULL THEN NULL ELSE thread_id+10000000 END,CASE WHEN issue_id IS NULL THEN NULL ELSE issue_id+10000000 END,created_at FROM collection_exclusions WHERE user_id=1
-- NEXT_STATEMENT
INSERT INTO dependency_groups (id,user_id,name,created_at) SELECT id+10000000,23199,name,created_at FROM dependency_groups WHERE user_id=1
-- NEXT_STATEMENT
INSERT INTO dependency_group_memberships (id,group_id,thread_id,issue_id,sequence_order) SELECT m.id+10000000,m.group_id+10000000,CASE WHEN m.thread_id IS NULL THEN NULL ELSE m.thread_id+10000000 END,CASE WHEN m.issue_id IS NULL THEN NULL ELSE m.issue_id+10000000 END,m.sequence_order FROM dependency_group_memberships m JOIN dependency_groups g ON g.id=m.group_id WHERE g.user_id=1
-- NEXT_STATEMENT
INSERT INTO reading_orders (id,name,description,user_id) SELECT id+10000000,name,description,23199 FROM reading_orders WHERE user_id=1
-- NEXT_STATEMENT
INSERT INTO reading_order_items (id,reading_order_id,thread_id,position,issue_number) SELECT i.id+10000000,i.reading_order_id+10000000,i.thread_id+10000000,i.position,i.issue_number FROM reading_order_items i JOIN reading_orders o ON o.id=i.reading_order_id WHERE o.user_id=1
-- NEXT_STATEMENT
INSERT INTO thread_release_follows (id,thread_id,external_identity_id,append_list_id,enabled,last_synced_at,created_at,updated_at) SELECT f.id+10000000,f.thread_id+10000000,f.external_identity_id,CASE WHEN f.append_list_id IS NULL THEN NULL ELSE f.append_list_id+10000000 END,f.enabled,f.last_synced_at,f.created_at,f.updated_at FROM thread_release_follows f JOIN threads t ON t.id=f.thread_id WHERE t.user_id=1
-- NEXT_STATEMENT
INSERT INTO cbl_adoption_receipts (id,user_id,cbl_source_list_id,custom_cbl_list_id,request_fingerprint,created_at) SELECT id+10000000,23199,cbl_source_list_id,CASE WHEN custom_cbl_list_id IS NULL THEN NULL ELSE custom_cbl_list_id+10000000 END,request_fingerprint,created_at FROM cbl_adoption_receipts WHERE user_id=1
-- NEXT_STATEMENT
INSERT INTO tags (id,name,normalized_name,scope,owner_user_id,color,created_at,updated_at) SELECT id+10000000,name,normalized_name,scope,23199,color,created_at,updated_at FROM tags WHERE owner_user_id=1
-- NEXT_STATEMENT
INSERT INTO tag_assignments (id,tag_id,target_type,target_id,created_at) SELECT a.id+10000000,a.tag_id+10000000,a.target_type,CASE WHEN a.target_type IN ('thread','series','issue') THEN a.target_id+10000000 ELSE a.target_id END,a.created_at FROM tag_assignments a JOIN tags t ON t.id=a.tag_id WHERE t.owner_user_id=1
-- NEXT_STATEMENT
DO $verify$ BEGIN
 IF (SELECT count(*) FROM threads WHERE user_id=1) IS DISTINCT FROM (SELECT count(*) FROM threads WHERE user_id=23199) THEN RAISE EXCEPTION 'thread count mismatch'; END IF;
 IF (SELECT count(*) FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=1) IS DISTINCT FROM (SELECT count(*) FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199) THEN RAISE EXCEPTION 'issue count mismatch'; END IF;
 IF (SELECT count(*) FROM dependencies d JOIN issues i ON i.id=d.source_issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=1) IS DISTINCT FROM (SELECT count(*) FROM dependencies d JOIN issues i ON i.id=d.source_issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199) THEN RAISE EXCEPTION 'dependency count mismatch'; END IF;
 IF (SELECT count(*) FROM custom_cbl_lists WHERE user_id=1) IS DISTINCT FROM (SELECT count(*) FROM custom_cbl_lists WHERE user_id=23199) THEN RAISE EXCEPTION 'list count mismatch'; END IF;
 IF (SELECT count(*) FROM custom_cbl_entries e JOIN custom_cbl_lists l ON l.id=e.list_id WHERE l.user_id=1) IS DISTINCT FROM (SELECT count(*) FROM custom_cbl_entries e JOIN custom_cbl_lists l ON l.id=e.list_id WHERE l.user_id=23199) THEN RAISE EXCEPTION 'list entry count mismatch'; END IF;
 IF EXISTS(SELECT 1 FROM issues s JOIN threads t ON t.id=s.thread_id LEFT JOIN issues q ON q.id=s.id+10000000 WHERE t.user_id=1 AND (q.id IS NULL OR q.status IS DISTINCT FROM s.status OR q.thread_id IS DISTINCT FROM s.thread_id+10000000)) THEN RAISE EXCEPTION 'QA issue progress/owner mismatch'; END IF;
 IF EXISTS(SELECT 1 FROM threads s LEFT JOIN threads q ON q.id=s.id+10000000 WHERE s.user_id=1 AND (q.id IS NULL OR q.title IS DISTINCT FROM s.title OR q.next_unread_issue_id IS DISTINCT FROM CASE WHEN s.next_unread_issue_id IS NULL THEN NULL ELSE s.next_unread_issue_id+10000000 END)) THEN RAISE EXCEPTION 'QA thread/frontier mismatch'; END IF;
 IF EXISTS(SELECT 1 FROM custom_cbl_entries s JOIN custom_cbl_lists l ON l.id=s.list_id LEFT JOIN custom_cbl_entries q ON q.id=s.id+10000000 WHERE l.user_id=1 AND (q.id IS NULL OR q.list_id IS DISTINCT FROM s.list_id+10000000 OR q.issue_id IS DISTINCT FROM s.issue_id+10000000 OR q.position IS DISTINCT FROM s.position OR q.gate IS DISTINCT FROM s.gate OR q.skipped IS DISTINCT FROM s.skipped)) THEN RAISE EXCEPTION 'QA strict-list gate or order mismatch'; END IF;
 IF EXISTS(SELECT 1 FROM thread_external_series_mappings s JOIN threads t ON t.id=s.thread_id LEFT JOIN thread_external_series_mappings q ON q.id=s.id+10000000 WHERE t.user_id=1 AND (q.id IS NULL OR q.thread_id IS DISTINCT FROM s.thread_id+10000000 OR q.external_identity_id IS DISTINCT FROM s.external_identity_id OR q.status IS DISTINCT FROM s.status)) THEN RAISE EXCEPTION 'QA ComicVine thread mapping mismatch'; END IF;
 IF EXISTS(SELECT 1 FROM dependencies s JOIN issues i ON i.id=s.source_issue_id JOIN threads t ON t.id=i.thread_id LEFT JOIN dependencies q ON q.id=s.id+10000000 WHERE t.user_id=1 AND (q.id IS NULL OR q.source_issue_id IS DISTINCT FROM s.source_issue_id+10000000 OR q.target_issue_id IS DISTINCT FROM s.target_issue_id+10000000 OR q.origin IS DISTINCT FROM s.origin OR q.classification IS DISTINCT FROM s.classification)) THEN RAISE EXCEPTION 'QA prerequisite dependency mismatch'; END IF;
 IF (SELECT count(*) FROM thread_external_series_mappings m JOIN threads t ON t.id=m.thread_id WHERE t.user_id=1) IS DISTINCT FROM (SELECT count(*) FROM thread_external_series_mappings m JOIN threads t ON t.id=m.thread_id WHERE t.user_id=23199) THEN RAISE EXCEPTION 'thread mapping count mismatch'; END IF;
 IF (SELECT count(*) FROM issue_external_identity_mappings m JOIN issues i ON i.id=m.issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=1) IS DISTINCT FROM (SELECT count(*) FROM issue_external_identity_mappings m JOIN issues i ON i.id=m.issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199) THEN RAISE EXCEPTION 'issue mapping count mismatch'; END IF;
 IF (SELECT count(*) FROM mapping_evidence me JOIN issue_external_identity_mappings m ON m.id=me.issue_identity_mapping_id JOIN issues i ON i.id=m.issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=1) IS DISTINCT FROM (SELECT count(*) FROM mapping_evidence me JOIN issue_external_identity_mappings m ON m.id=me.issue_identity_mapping_id JOIN issues i ON i.id=m.issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199) THEN RAISE EXCEPTION 'mapping evidence count mismatch'; END IF;
 END $verify$
