//! Attach exact provider identities as a set, under the correction lock. Imports
//! never revise an existing decision, even when the importer is an editor.
use crate::{db, issue_identity::DbExec, ApiError};

pub(crate) async fn attach_batch(
    tx: &impl DbExec,
    actor: i32,
    pairs: &[(i32, i32)],
    source: &str,
) -> Result<(), ApiError> {
    if pairs.is_empty() {
        return Ok(());
    }
    let (ids, external): (Vec<_>, Vec<_>) = pairs.iter().copied().unzip();
    let result = tx.run_query_one(
        "WITH requested AS (SELECT DISTINCT * FROM unnest($1::int[], $2::int[]) r(issue,ext)),
         facts AS (
            SELECT r.*, i.thread_id, i.global_issue_mapping_id old_issue,
                   t.global_series_mapping_id old_series, e.external_id eid,
                   e.metadata_json #>> '{volume,id}' volume,
                   e.metadata_json->>'issue_number' number,
                   s.id sid, s.external_id vid, u.is_admin AND u.can_edit_comicvine editor
            FROM requested r JOIN issues i ON i.id=r.issue
            JOIN threads t ON t.id=i.thread_id AND t.user_id=$3
            JOIN users u ON u.id=t.user_id
            JOIN external_identities e ON e.id=r.ext AND e.provider='comicvine' AND e.entity_type='issue'
            LEFT JOIN LATERAL (
                SELECT v.id,v.external_id FROM thread_external_series_mappings m
                JOIN external_identities v ON v.id=m.external_identity_id
                WHERE m.thread_id=t.id AND m.status='confirmed' AND v.provider='comicvine' AND v.entity_type='series'
            ) s ON true
         ), new_series AS (
            INSERT INTO global_comicvine_series_mappings
              (identity_key,external_identity_id,edition_key,publisher_key,volume_key,status,provenance_source,decided_by_user_id,decided_at)
            SELECT DISTINCT 'identity:comicvine:series:'||vid,sid,'series-edition:comicvine:'||vid,'',vid,'confirmed',$4,$3,now()
            FROM facts WHERE editor AND sid IS NOT NULL
            ON CONFLICT (external_identity_id) DO NOTHING RETURNING id,external_identity_id
         ), parents AS (
            SELECT f.*,coalesce(p.id,n.id,old_series) parent
            FROM facts f LEFT JOIN global_comicvine_series_mappings p ON p.external_identity_id=f.sid AND p.status='confirmed'
            LEFT JOIN new_series n ON n.external_identity_id=f.sid
         ), new_issues AS (
            INSERT INTO global_comicvine_issue_mappings
              (identity_key,external_identity_id,edition_key,series_mapping_id,publisher_key,volume_key,issue_number_key,status,provenance_source,decided_by_user_id,decided_at)
            SELECT DISTINCT 'identity:comicvine:issue:'||eid,ext,'issue-edition:comicvine:'||eid,parent,'',coalesce(vid,volume,''),
                   coalesce(public.normalize_comicvine_issue_label(number),''),'confirmed',$4,$3,now()
            FROM parents WHERE editor AND (sid IS NULL OR parent IS NOT NULL)
            ON CONFLICT (external_identity_id) DO NOTHING RETURNING id,external_identity_id
         ), links AS (
            SELECT f.*,coalesce(g.id,n.id) target,g.series_mapping_id expected_parent,g.volume_key
            FROM parents f LEFT JOIN global_comicvine_issue_mappings g ON g.external_identity_id=f.ext AND g.status='confirmed'
            LEFT JOIN new_issues n ON n.external_identity_id=f.ext
         ), personal AS (
            INSERT INTO issue_external_identity_mappings
              (issue_id,external_identity_id,status,evidence_source,evidence_json,confidence,created_at,updated_at)
            SELECT DISTINCT issue,ext,'confirmed',$4,'{}'::jsonb,1.0,now(),now() FROM links
            ON CONFLICT (issue_id,external_identity_id) DO UPDATE SET status='confirmed',evidence_source=$4,updated_at=now()
            WHERE issue_external_identity_mappings.status <> 'confirmed'
         ), linked_series AS (
            UPDATE threads t SET global_series_mapping_id=l.parent FROM links l
            WHERE t.id=l.thread_id AND l.parent IS NOT NULL AND t.global_series_mapping_id IS NULL
         ), linked_issues AS (
            UPDATE issues i SET global_issue_mapping_id=l.target FROM links l
            WHERE i.id=l.issue AND l.target IS NOT NULL AND i.global_issue_mapping_id IS NULL
         ) SELECT (SELECT count(*) FROM requested)=(SELECT count(DISTINCT issue) FROM links)
           AND NOT EXISTS (SELECT issue FROM links GROUP BY issue HAVING count(*)>1)
           AND NOT EXISTS (SELECT 1 FROM links l WHERE old_issue <> target OR old_series <> parent
             OR (old_issue IS NOT NULL AND target IS NULL) OR expected_parent <> parent
             OR vid <> nullif(volume,'') OR vid <> nullif(volume_key,'')
             OR EXISTS (SELECT 1 FROM issue_external_identity_mappings m JOIN external_identities e ON e.id=m.external_identity_id
                        WHERE m.issue_id=l.issue AND m.status='confirmed' AND e.provider='comicvine' AND e.id<>l.ext))",
        &[&ids,&external,&actor,&source],
    ).await.map_err(db::query_error)?;
    if !result.get::<_, bool>(0) {
        return Err(ApiError::Conflict("Conflicting ComicVine identity evidence".into()));
    }
    Ok(())
}
