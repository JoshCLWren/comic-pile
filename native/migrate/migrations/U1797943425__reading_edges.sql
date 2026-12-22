-- #7784: canonical stored constraints; no cache or new write path.
-- V1 already supplies ix_dependencies_target_issue_id, uq_dependency_issue_edge
-- (source_issue_id first), uq_custom_cbl_entry_position and uq_issue_thread_position.
-- The last three are UNIQUE constraints backed by B-trees. Do not duplicate them.
CREATE VIEW public.reading_edges (user_id, source_issue_id, target_issue_id, edge_kind) AS
SELECT owner.user_id, graph.src, target.id, graph.kind
FROM public.issues target
JOIN public.threads owner ON owner.id=target.thread_id
CROSS JOIN LATERAL (
  WITH RECURSIVE
  -- Anchor incoming lookups at target's PK. Only threads connected by a
  -- list or prerequisite can affect its hard/soft ordering. Kahn order
  -- between disconnected components cannot change a component's edge set.
  component(id) AS (
    SELECT target.thread_id
    UNION
    SELECT neighbor.id FROM component cur CROSS JOIN LATERAL (
      SELECT ni.thread_id AS id FROM public.issues ci
      JOIN public.custom_cbl_entries ce ON ce.issue_id=ci.id
      JOIN public.custom_cbl_lists l ON l.id=ce.list_id AND l.user_id=owner.user_id
      JOIN public.custom_cbl_entries ne ON ne.list_id=l.id
      JOIN public.issues ni ON ni.id=ne.issue_id
      WHERE ci.thread_id=cur.id
      UNION ALL
      SELECT ni.thread_id FROM public.issues ci JOIN public.dependencies d ON d.source_issue_id=ci.id
      JOIN public.issues ni ON ni.id=d.target_issue_id WHERE ci.thread_id=cur.id
      UNION ALL
      SELECT ni.thread_id FROM public.issues ci JOIN public.dependencies d ON d.target_issue_id=ci.id
      JOIN public.issues ni ON ni.id=d.source_issue_id WHERE ci.thread_id=cur.id
    ) neighbor JOIN public.threads nt ON nt.id=neighbor.id AND nt.user_id=owner.user_id
  ),
  threads AS MATERIALIZED (
    SELECT t.id, t.status, t.catalog_series_id FROM component c JOIN public.threads t ON t.id=c.id WHERE t.user_id = owner.user_id
  ),
  issues AS MATERIALIZED (
    SELECT i.id, i.thread_id, i.position, i.status, i.catalog_issue_id,
           lag(i.id) OVER (PARTITION BY i.thread_id ORDER BY i.position, i.id) AS prev
    FROM threads t JOIN public.issues i ON i.thread_id = t.id
    WHERE i.merged_into_issue_id IS NULL
  ),
  lists AS (
    SELECT l.id, l.mode FROM public.custom_cbl_lists l WHERE l.user_id = owner.user_id AND EXISTS (SELECT FROM public.custom_cbl_entries ce JOIN issues ci ON ci.id=ce.issue_id WHERE ce.list_id=l.id)
  ),
  entries AS MATERIALIZED (
    SELECT e.list_id, l.mode, e.issue_id, i.thread_id, e.position, e.gate,
           lag(e.issue_id) OVER (PARTITION BY e.list_id ORDER BY e.position,e.id) AS prev
    FROM lists l JOIN public.custom_cbl_entries e ON e.list_id=l.id
    JOIN issues i ON i.id=e.issue_id WHERE NOT e.skipped
  ),
  identities AS (
    SELECT t.id AS thread_id, v.provider, v.external_id, v.entity_type
    FROM threads t JOIN public.thread_external_series_mappings m ON m.thread_id=t.id AND m.status='confirmed'
    JOIN public.external_identities v ON v.id=m.external_identity_id
    UNION ALL
    SELECT t.id,v.provider,v.external_id,v.entity_type FROM threads t
    JOIN public.catalog_series s ON s.id=t.catalog_series_id
    JOIN public.external_identities v ON v.id=s.canonical_external_identity_id
  ),
  issue_ids AS (
    SELECT i.id, v.provider, x.value FROM issues i
    JOIN public.issue_external_identity_mappings m ON m.issue_id=i.id AND m.status='confirmed'
    JOIN public.external_identities v ON v.id=m.external_identity_id
    CROSS JOIN LATERAL (VALUES
      (CASE WHEN v.entity_type='series' THEN v.external_id END),
      (coalesce(nullif(v.metadata_json->>'volume_id',''), nullif(v.metadata_json->'volume'->>'id','')))
    ) x(value) WHERE x.value IS NOT NULL
    UNION ALL
    SELECT i.id, v.provider,v.external_id FROM issues i
    JOIN public.catalog_issues ci ON ci.id=i.catalog_issue_id
    JOIN public.catalog_series s ON s.id=ci.catalog_series_id
    JOIN public.external_identities v ON v.id=s.canonical_external_identity_id
  ),
  cuts AS (SELECT * FROM public.collection_exclusions WHERE user_id=owner.user_id),
  raw_overlaps AS (
    SELECT o.list_id,c.provider AS cp,c.external_id AS ci,w.provider AS wp,w.external_id AS wi
    FROM lists l JOIN public.custom_cbl_overlap_decisions o ON o.list_id=l.id AND o.user_id=owner.user_id
    JOIN public.external_identities c ON c.id=o.continuing_external_identity_id
    JOIN public.external_identities w ON w.id=o.waiting_external_identity_id
  ),
  -- Same keys as option_inputs::normalize_volume; a ComicVine numeric ID
  -- has no bounded integer representation (keep digits as text).
  tokens(p,v) AS (
    SELECT provider,external_id FROM identities UNION SELECT provider,value FROM issue_ids
    UNION SELECT provider,external_volume_id FROM cuts WHERE external_volume_id IS NOT NULL
    UNION SELECT cp,ci FROM raw_overlaps UNION SELECT wp,wi FROM raw_overlaps
  ),
  trimmed AS (
    SELECT p,v, lower(regexp_replace(p, '^[[:space:]]+|[[:space:]]+$', '', 'g')) AS provider,
           regexp_replace(v, '^[[:space:]]+|[[:space:]]+$', '', 'g') AS value FROM tokens
  ),
  keys AS (
    SELECT p,v,provider,
      CASE WHEN provider='comicvine' AND value ~ '^(4050-)?[0-9]+$'
           THEN coalesce(nullif(ltrim(regexp_replace(value,'^4050-',''),'0'),''),'0')
           ELSE value END AS volume FROM trimmed
  ),
  thread_volumes AS (
    SELECT s.thread_id,min(k.volume) AS volume FROM identities s
    JOIN keys k ON (k.p,k.v)=(s.provider,s.external_id)
    WHERE k.provider='comicvine' AND s.entity_type='series'
    GROUP BY s.thread_id HAVING count(DISTINCT k.volume)=1
  ),
  cut_keys AS (
    SELECT k.provider,k.volume FROM cuts c JOIN keys k ON (k.p,k.v)=(c.provider,c.external_volume_id)
  ),
  excluded(id) AS (
    SELECT i.id FROM issues i JOIN cuts c ON c.issue_id=i.id OR c.thread_id=i.thread_id
    UNION SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id
      WHERE t.status='excluded' AND i.status<>'read'
    UNION SELECT i.id FROM issues i JOIN identities s ON s.thread_id=i.thread_id
      JOIN keys k ON (k.p,k.v)=(s.provider,s.external_id) JOIN cut_keys x ON (x.provider,x.volume)=(k.provider,k.volume)
    UNION SELECT i.id FROM issue_ids i JOIN keys k ON (k.p,k.v)=(i.provider,i.value)
      JOIN cut_keys x ON (x.provider,x.volume)=(k.provider,k.volume)
  ),
  abandoned AS (SELECT e.id FROM excluded e JOIN issues i ON i.id=e.id WHERE i.status<>'read'),
  waits(list_id,continuing,waiting) AS (
    SELECT o.list_id,c.volume,w.volume FROM raw_overlaps o
    JOIN keys c ON (c.p,c.v)=(o.cp,o.ci) AND c.provider='comicvine'
    JOIN keys w ON (w.p,w.v)=(o.wp,o.wi) AND w.provider='comicvine'
  ),
  strict_entries AS (
    SELECT e.*,v.volume FROM entries e LEFT JOIN thread_volumes v ON v.thread_id=e.thread_id
    WHERE e.mode='strict'
  ),
  authored(src,dst,kind) AS (
    SELECT e.prev,e.issue_id,'list_order'::text FROM strict_entries e
    WHERE e.prev IS NOT NULL AND NOT EXISTS (SELECT FROM waits w WHERE w.list_id=e.list_id)
    UNION
    -- strict_covers: a candidate is visible if the target permits it and
    -- every intervening, target-permitted entry keeps its volume waiting.
    SELECT a.issue_id,b.issue_id,'list_order'
    FROM strict_entries b JOIN strict_entries a ON a.list_id=b.list_id AND a.position<b.position
    WHERE EXISTS (SELECT FROM waits w WHERE w.list_id=b.list_id)
      AND NOT EXISTS (SELECT FROM waits w WHERE (w.list_id,w.continuing,w.waiting)=(b.list_id,b.volume,a.volume))
      AND NOT EXISTS (
        SELECT FROM strict_entries k WHERE k.list_id=b.list_id AND k.position>a.position AND k.position<b.position
          AND NOT EXISTS (SELECT FROM waits w WHERE (w.list_id,w.continuing,w.waiting)=(b.list_id,b.volume,k.volume))
          AND NOT EXISTS (SELECT FROM waits w WHERE (w.list_id,w.continuing,w.waiting)=(b.list_id,k.volume,a.volume)))
    UNION
    SELECT a.issue_id,b.issue_id,'hold' FROM entries b JOIN entries a
      ON a.list_id=b.list_id AND a.position<b.position
    WHERE (a.gate='hold' OR b.gate='hold')
      AND NOT EXISTS (SELECT FROM entries h WHERE h.list_id=b.list_id AND h.gate='hold'
                      AND h.position>a.position AND h.position<b.position)
    UNION
    SELECT a.issue_id,b.issue_id,'after_previous' FROM entries b
    CROSS JOIN LATERAL (SELECT e.issue_id FROM entries e WHERE e.list_id=b.list_id AND e.position<b.position
      AND NOT EXISTS (SELECT FROM excluded x WHERE x.id=e.issue_id) ORDER BY e.position DESC LIMIT 1) a
    WHERE b.gate='after_previous'
    UNION
    SELECT d.source_issue_id,d.target_issue_id,'prerequisite' FROM issues i
    JOIN public.dependencies d ON d.target_issue_id=i.id JOIN issues s ON s.id=d.source_issue_id
    WHERE d.origin='reader' OR (d.origin IS NULL AND
     (d.note IS NULL OR (d.note NOT LIKE 'cbl-order:%' AND d.note NOT LIKE 'canonical:rule:%')))
  ),
  natural_edges AS (
    SELECT i.prev AS src,i.id AS dst,
           EXISTS (SELECT FROM strict_entries s WHERE s.thread_id=i.thread_id) AS curated
    FROM issues i WHERE i.prev IS NOT NULL AND NOT EXISTS
      (SELECT FROM entries u WHERE u.mode='unordered' AND u.issue_id=i.id)
  ),
  fixed(src,dst,kind) AS (
    SELECT * FROM authored UNION SELECT src,dst,'series_order' FROM natural_edges WHERE NOT curated
  ),
  -- Curated series order is a soft constraint. Honor every hard edge first.
  -- The canonical stable Kahn pass prefers a satisfied natural predecessor,
  -- breaking a stall only at a ready authored source (thread,position,id tie-break).
  -- Threads without any strict members do not require this pass.
  needs_ranks AS (
    SELECT EXISTS (SELECT FROM natural_edges WHERE curated) AND EXISTS (
      SELECT FROM fixed f JOIN issues a ON a.id=f.src JOIN issues b ON b.id=f.dst
      WHERE (a.thread_id,a.position,a.id)>=(b.thread_id,b.position,b.id)
    ) AS yes
  ),
  ranks(done) AS (
    SELECT ARRAY[]::integer[] FROM needs_ranks WHERE yes
    UNION ALL
    SELECT r.done || next_issue.id FROM ranks r CROSS JOIN LATERAL (
      SELECT i.id FROM issues i LEFT JOIN natural_edges n ON n.curated AND n.dst=i.id
      WHERE NOT i.id=ANY(r.done)
        AND NOT EXISTS (SELECT FROM fixed f WHERE f.dst=i.id AND NOT f.src=ANY(r.done))
        AND (n.src IS NULL OR n.src=ANY(r.done) OR EXISTS (SELECT FROM fixed f WHERE f.src=i.id))
      ORDER BY CASE WHEN n.src IS NULL OR n.src=ANY(r.done) THEN 0 ELSE 1 END,
               i.thread_id,i.position,i.id LIMIT 1
    ) next_issue
  ),
  resolved(id,ord) AS (
    SELECT x.id,x.ord FROM (SELECT done FROM ranks ORDER BY cardinality(done) DESC LIMIT 1) r
    CROSS JOIN LATERAL unnest(r.done) WITH ORDINALITY x(id,ord)
  ),
  direct(src,dst,kind) AS (
    SELECT * FROM fixed UNION
    SELECT n.src,n.dst,'series_order' FROM natural_edges n
    LEFT JOIN resolved a ON a.id=n.src LEFT JOIN resolved b ON b.id=n.dst
    WHERE n.curated AND (NOT (SELECT yes FROM needs_ranks) OR a.ord<b.ord OR EXISTS (SELECT FROM fixed f WHERE f.src=n.src AND f.dst=n.dst))
  ),
  -- UNION (not UNION ALL) bounds cyclic walks to distinct reachable pairs.
  via(src,dst) AS (
    SELECT d.src,d.dst FROM direct d JOIN abandoned x ON x.id=d.dst
    WHERE NOT EXISTS (SELECT FROM excluded e WHERE e.id=d.src)
    UNION SELECT v.src,d.dst FROM via v JOIN direct d ON d.src=v.dst
    JOIN abandoned x ON x.id=d.dst
  )
  SELECT d.src,d.dst,d.kind FROM direct d WHERE NOT EXISTS
    (SELECT FROM abandoned x WHERE x.id IN(d.src,d.dst))
  UNION
  SELECT v.src,d.dst,'exclusion_bypass' FROM via v JOIN direct d ON d.src=v.dst
  WHERE v.src<>d.dst AND NOT EXISTS (SELECT FROM abandoned x WHERE x.id=d.dst)
    AND NOT EXISTS (SELECT FROM direct e WHERE (e.src,e.dst)=(v.src,d.dst))
) graph WHERE graph.dst=target.id AND target.merged_into_issue_id IS NULL;
