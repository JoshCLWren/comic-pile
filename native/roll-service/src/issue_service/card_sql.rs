//! Production issue-card queries. The two endpoints bind differently, but
//! share the same projection and confirmed-mapping precedence.

pub(super) fn single() -> String {
    project("$2", "i.id=$1 AND t.user_id=$2")
}

pub(super) fn batch() -> String {
    project("$1", "t.user_id=$1 AND i.id=ANY($2::int[])")
}

fn project(owner: &str, predicate: &str) -> String {
    // #7874: read the typed column filled at import (#7577), not the archive
    // `metadata_json`. A LEFT JOIN keeps the elected mapping the same when
    // its identity has no typed row.
    let cover = crate::issue_cover::typed_cover_sql("cv.cover_image_url");
    format!(
        "SELECT i.id, i.thread_id, t.title, i.issue_number,
                NULLIF(BTRIM(i.issue_number_alias), '') AS issue_number_alias,
                i.status,
                to_char(i.read_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"'),
                (SELECT e.rating FROM events e WHERE e.user_id={owner} AND e.issue_id=i.id
                    AND e.type='rate' AND e.rating IS NOT NULL
                    AND e.undone_by_snapshot_id IS NULL
                    ORDER BY e.timestamp DESC, e.id DESC LIMIT 1),
                COALESCE(mapping.status, 'unmapped'), mapping.external_id,
                mapping.provider_issue_number,
                mapping.cover_url
         FROM issues i
         JOIN threads t ON t.id=i.thread_id
         LEFT JOIN LATERAL (
             SELECT m.status, x.external_id,
                 CASE WHEN m.status='confirmed' THEN
                     NULLIF(BTRIM(COALESCE(
                         -- metadata-json-archive-read: issue cards still read the provider issue number from the archive fallback chain (#7575)
                         x.metadata_json->>'issue_number',
                         x.metadata_json#>>'{{raw_provider_payload,issue_number}}'
                     )), '')
                 ELSE NULL END AS provider_issue_number,
                 CASE WHEN m.status='confirmed' THEN {cover}
                 ELSE NULL END AS cover_url
             FROM issue_external_identity_mappings m
             JOIN external_identities x ON x.id=m.external_identity_id
             LEFT JOIN comicvine_issues cv ON cv.external_identity_id=x.id
             WHERE m.issue_id=i.id AND x.entity_type='issue'
               AND m.status<>'rejected'
               AND x.provider = 'comicvine'
             ORDER BY (m.status='confirmed') DESC, m.confidence DESC NULLS LAST,
                      m.updated_at DESC, m.id DESC
             LIMIT 1
         ) mapping ON true
         WHERE {predicate}"
    )
}
