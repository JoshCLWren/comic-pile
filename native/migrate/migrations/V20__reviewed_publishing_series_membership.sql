-- Reviewed moves of already-read material. The reader's CBL, all unread
-- issues and the relative order of existing issues in each series are retained.
SET LOCAL search_path TO pg_catalog, public;
SELECT pg_advisory_xact_lock(699001,1);

CREATE TEMP TABLE cv_destinations (
    volume text PRIMARY KEY, existing_id integer, title text NOT NULL, target_id integer
) ON COMMIT DROP;
INSERT INTO cv_destinations(volume,existing_id,title) VALUES
 ('5765',1021198,'Starman Annual'), ('3623',1021194,'Alpha Flight Annual'),
 ('6800',18812,'Stars and S.T.R.I.P.E.'), ('2133',16921,'The X-Men'),
 ('3796',16766,'Justice League'), ('3798',16769,'Justice League International'),
 ('21652',3464,'Supreme'), ('21651',NULL,'Supreme: The New Adventures'),
 ('33613',NULL,'Starman Secret Files'), ('25663',NULL,'Starman 80 Page Giant'),
 ('25380',NULL,'Starman: The Mist'), ('32514',NULL,'JSA: All Stars'),
 ('60444',NULL,'Generation X ''97'), ('21334',NULL,'X-Men 2001'),
 ('27270',NULL,'WildC.A.T.s Annual'), ('26461',NULL,'The Authority Annual 2000'),
 ('22701',NULL,'The Power of SHAZAM! Annual'), ('61190',NULL,'The All New Exiles: Infinity'),
 ('62790',NULL,'Wizard Presents: The Maxx');

CREATE TEMP TABLE cv_move_manifest (source_id int, issue_id int PRIMARY KEY, cv text, volume text)
ON COMMIT DROP;
INSERT INTO cv_move_manifest VALUES
 (84,26297,'123437','60444'),
 (88,247,'105729','3796'),
 (88,248,'28244','3796'),
 (88,249,'28362','3796'),
 (88,250,'28476','3796'),
 (88,251,'28587','3796'),
 (88,252,'28709','3796'),
 (88,253,'28828','3798'),
 (88,254,'106838','3798'),
 (88,255,'29168','3798'),
 (88,256,'29283','3798'),
 (88,257,'29392','3798'),
 (88,258,'29502','3798'),
 (88,259,'29616','3798'),
 (88,260,'29726','3798'),
 (88,261,'29852','3798'),
 (88,262,'29964','3798'),
 (88,263,'30084','3798'),
 (88,264,'30209','3798'),
 (88,265,'30337','3798'),
 (88,266,'30455','3798'),
 (88,267,'30505','3798'),
 (88,268,'30711','3798'),
 (88,269,'30807','3798'),
 (88,270,'30913','3798'),
 (88,271,'31128','3798'),
 (89,22879,'166159','27270'),
 (98,2361,'128914','21334'),
 (180,101797,'78395','5765'),
 (180,11029,'218225','33613'),
 (180,101798,'151228','25663'),
 (180,101799,'149831','25380'),
 (180,101801,'205829','32514'),
 (180,101802,'48618','6800'),
 (185,22873,'26258','3623'),
 (305,1669,'6694','2133'),
 (305,1670,'6787','2133'),
 (305,1671,'6946','2133'),
 (305,1672,'7032','2133'),
 (305,1673,'7114','2133'),
 (305,1674,'7207','2133'),
 (305,1675,'7310','2133'),
 (305,1676,'7431','2133'),
 (305,1677,'7559','2133'),
 (305,1678,'7674','2133'),
 (305,1679,'7782','2133'),
 (305,1680,'7900','2133'),
 (305,1681,'8037','2133'),
 (305,1682,'8170','2133'),
 (305,1683,'8238','2133'),
 (305,1684,'8315','2133'),
 (305,1685,'8375','2133'),
 (305,1686,'8435','2133'),
 (305,1687,'8498','2133'),
 (305,1688,'8553','2133'),
 (305,1689,'8621','2133'),
 (305,1690,'8674','2133'),
 (305,1691,'8740','2133'),
 (305,1692,'8819','2133'),
 (305,1693,'8885','2133'),
 (305,1694,'8951','2133'),
 (305,1695,'9025','2133'),
 (305,1696,'9098','2133'),
 (305,1697,'9162','2133'),
 (305,1698,'9234','2133'),
 (305,1699,'9302','2133'),
 (305,1700,'9364','2133'),
 (305,1701,'9434','2133'),
 (305,1702,'9493','2133'),
 (305,1703,'9565','2133'),
 (305,1704,'9625','2133'),
 (305,1705,'9695','2133'),
 (305,1706,'9763','2133'),
 (305,1707,'9825','2133'),
 (305,1708,'9888','2133'),
 (305,1709,'9945','2133'),
 (305,1710,'105594','2133'),
 (305,1711,'114499','2133'),
 (305,1712,'114520','2133'),
 (305,1713,'123659','2133'),
 (305,1714,'123671','2133'),
 (305,1715,'123672','2133'),
 (305,1716,'123673','2133'),
 (305,1717,'123674','2133'),
 (305,1718,'114340','2133'),
 (305,1719,'114405','2133'),
 (305,1720,'10002','2133'),
 (305,1721,'10056','2133'),
 (305,1722,'10107','2133'),
 (305,1723,'10163','2133'),
 (305,1724,'10215','2133'),
 (305,1725,'10270','2133'),
 (305,1726,'10317','2133'),
 (305,1727,'10366','2133'),
 (305,1728,'10417','2133'),
 (305,1729,'10475','2133'),
 (305,1730,'10526','2133'),
 (305,1731,'10580','2133'),
 (305,1732,'10635','2133'),
 (305,1733,'10676','2133'),
 (305,1734,'10724','2133'),
 (305,1735,'11168','2133'),
 (305,1736,'11288','2133'),
 (305,1737,'11391','2133'),
 (305,1738,'11499','2133'),
 (305,1739,'11611','2133'),
 (305,1740,'11728','2133'),
 (305,1741,'11855','2133'),
 (305,1742,'12004','2133'),
 (305,1743,'12133','2133'),
 (305,1744,'12280','2133'),
 (305,1745,'12432','2133'),
 (305,1746,'12592','2133'),
 (305,1747,'12757','2133'),
 (305,1748,'12945','2133'),
 (305,1749,'13130','2133'),
 (305,1750,'13302','2133'),
 (305,1751,'13500','2133'),
 (305,1752,'13724','2133'),
 (305,1753,'13899','2133'),
 (305,1754,'14080','2133'),
 (305,1755,'14214','2133'),
 (305,1756,'14361','2133'),
 (305,1757,'14516','2133'),
 (305,1758,'14696','2133'),
 (305,1759,'14866','2133'),
 (305,1760,'15083','2133'),
 (305,1761,'15298','2133'),
 (305,1762,'15508','2133'),
 (305,1763,'15711','2133'),
 (305,1764,'15889','2133'),
 (305,1765,'16100','2133'),
 (305,1766,'16278','2133'),
 (305,1767,'16440','2133'),
 (305,1768,'16618','2133'),
 (305,1769,'16800','2133'),
 (305,1770,'16981','2133'),
 (305,1771,'17209','2133'),
 (305,1772,'17371','2133'),
 (305,1773,'17526','2133'),
 (305,1774,'17708','2133'),
 (305,1775,'17894','2133'),
 (305,1776,'18064','2133'),
 (305,1777,'18267','2133'),
 (305,1778,'18435','2133'),
 (305,1779,'18598','2133'),
 (305,1780,'18757','2133'),
 (305,1781,'18837','2133'),
 (305,1782,'18916','2133'),
 (305,1783,'18985','2133'),
 (305,1784,'19060','2133'),
 (305,1785,'19210','2133'),
 (305,1786,'19317','2133'),
 (305,1787,'19386','2133'),
 (305,1788,'19455','2133'),
 (305,1789,'19525','2133'),
 (305,1790,'19592','2133'),
 (305,1791,'123628','2133'),
 (305,1792,'19726','2133'),
 (305,1793,'19794','2133'),
 (305,1794,'19865','2133'),
 (305,1795,'19934','2133'),
 (305,1796,'20006','2133'),
 (305,1797,'20114','2133'),
 (305,1798,'20186','2133'),
 (305,1799,'20258','2133'),
 (305,1800,'20333','2133'),
 (305,1801,'20403','2133'),
 (305,1802,'20477','2133'),
 (305,1803,'20546','2133'),
 (305,1804,'20613','2133'),
 (305,1805,'20681','2133'),
 (305,1806,'20751','2133'),
 (305,1807,'20812','2133'),
 (305,1808,'20884','2133'),
 (305,1809,'20988','2133'),
 (311,26307,'136126','22701'),
 (3532,1119273,'157955','26461'),
 (16865,100366,'130707','21651'),
 (16865,100367,'130798','21651'),
 (16865,100368,'130800','21651'),
 (16865,100369,'130795','21651'),
 (16865,100370,'130797','21651'),
 (16865,100371,'130802','21651'),
 (16865,100372,'130708','21652'),
 (16865,100373,'130756','21652'),
 (16865,100374,'130758','21652'),
 (16865,100375,'130762','21652'),
 (16865,100376,'130765','21652'),
 (16865,100377,'130757','21652'),
 (16865,100378,'130759','21652'),
 (16879,100439,'107501','61190'),
 (16899,100546,'170912','62790'),
 (16769,99903,'28244','3796'),
 (16769,99904,'28362','3796');

-- The validation copy resolved these exact rows to an already-owned copy at
-- the verified destination. Preserve both records; do not infer new exceptions.
ALTER TABLE cv_move_manifest ADD COLUMN retain_duplicate boolean NOT NULL DEFAULT false;
UPDATE cv_move_manifest SET retain_duplicate=true WHERE issue_id IN (
    247,248,249,250,251,252,253,254,255,256,257,258,
    259,260,261,262,263,264,265,266,267,268,269,270,
    271,1669,1670,1671,1672,1673,1674,1675,1676,1678,1679,1680,
    1681,1682,1683,1684,1685,1686,1687,1688,1689,1690,1762,1763,
    1764,1765,1766,1767,1768,1769,1770,1771,1773,1774,1775,1776,
    1777,1778,1779,1780,1781,1782,1783,1784,1785,1786,1787,1788,
    1789,1790,1791,1792,1793,1794,1795,1796,1797,1798,1799,1801,
    1802,1803,1804,1805,1806,1807,1808,1809,99903,99904,100375
);

-- Build reviewed source evidence
CREATE TEMP TABLE cv_move_evidence ON COMMIT DROP AS
SELECT r.*,i.position AS prior_position,e.id AS identity_id,
       e.metadata_json->>'issue_number' AS number
FROM cv_move_manifest r
JOIN issues i ON i.id=r.issue_id AND i.thread_id=r.source_id AND i.status='read'
 AND i.merged_into_issue_id IS NULL
JOIN threads t ON t.id=i.thread_id AND t.user_id=1
JOIN issue_external_identity_mappings m ON m.issue_id=i.id AND m.status='confirmed'
JOIN external_identities e ON e.id=m.external_identity_id AND e.provider='comicvine' AND e.entity_type='issue'
 AND e.external_id=r.cv AND public.cached_comicvine_volume(e.metadata_json)=r.volume
WHERE NULLIF(e.metadata_json->>'issue_number','') IS NOT NULL;

-- Explicit destination IDs must still have confirmed evidence for this volume.
UPDATE cv_destinations d SET target_id=t.id FROM threads t
WHERE t.id=d.existing_id AND t.user_id=1 AND EXISTS (
    SELECT FROM thread_external_series_mappings m JOIN external_identities e ON e.id=m.external_identity_id
    WHERE m.thread_id=t.id AND m.status='confirmed' AND e.provider='comicvine'
      AND e.entity_type='series' AND e.external_id=d.volume
);
-- Reuse a subsequently mapped destination before considering creation.
WITH existing AS (
    SELECT d.volume,min(t.id) AS id FROM cv_destinations d
    JOIN external_identities e ON e.provider='comicvine' AND e.entity_type='series' AND e.external_id=d.volume
    JOIN thread_external_series_mappings m ON m.external_identity_id=e.id AND m.status='confirmed'
    JOIN threads t ON t.id=m.thread_id AND t.user_id=1
    WHERE d.existing_id IS NULL AND NOT EXISTS (
        SELECT FROM cv_move_manifest r WHERE r.source_id=t.id AND r.volume=d.volume)
    GROUP BY d.volume HAVING count(DISTINCT t.id)=1
)
UPDATE cv_destinations d SET target_id=x.id FROM existing x WHERE x.volume=d.volume;

CREATE TEMP TABLE cv_new_series ON COMMIT DROP AS
SELECT d.volume,d.title,nextval('threads_id_seq')::int AS id
FROM cv_destinations d WHERE d.target_id IS NULL AND d.existing_id IS NULL
AND EXISTS (SELECT FROM cv_move_evidence r WHERE r.volume=d.volume)
AND NOT EXISTS (SELECT FROM threads t WHERE t.user_id=1 AND lower(t.title)=lower(d.title))
AND NOT EXISTS (
    SELECT FROM external_identities e JOIN thread_external_series_mappings m ON m.external_identity_id=e.id
    JOIN threads t ON t.id=m.thread_id AND t.user_id=1
    WHERE e.external_id=d.volume AND e.provider='comicvine' AND e.entity_type='series'
      AND m.status='confirmed' AND NOT EXISTS (
          SELECT FROM cv_move_manifest r WHERE r.source_id=t.id AND r.volume=d.volume)
);
INSERT INTO threads(id,user_id,title,format,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
SELECT id,1,title,'Comic',0,(SELECT coalesce(max(queue_position),0) FROM threads WHERE user_id=1)
       + row_number() OVER (ORDER BY volume), 'completed',0,'completed',now()
FROM cv_new_series;
UPDATE cv_destinations d SET target_id=n.id FROM cv_new_series n WHERE n.volume=d.volume;

-- A provider's cached issue-to-volume relationship suffices to identify a volume
-- even when its own detail page has never been cached.
INSERT INTO external_identities(provider,entity_type,external_id,metadata_json,created_at,updated_at)
SELECT 'comicvine','series',d.volume,json_build_object('name',d.title),now(),now()
FROM cv_new_series d WHERE NOT EXISTS (SELECT FROM external_identities e WHERE e.external_id=d.volume
 AND e.provider='comicvine' AND e.entity_type='series');

INSERT INTO global_comicvine_series_mappings(identity_key,external_identity_id,edition_key,publisher_key,volume_key,status,provenance_source)
SELECT 'identity:comicvine:series:'||n.volume,e.id,'series-edition:comicvine:'||n.volume,'',n.volume,'confirmed','owner_review_6517'
FROM cv_new_series n JOIN external_identities e ON e.external_id=n.volume AND e.provider='comicvine' AND e.entity_type='series'
WHERE NOT EXISTS (SELECT FROM global_comicvine_series_mappings g WHERE g.external_identity_id=e.id);
INSERT INTO thread_external_series_mappings(thread_id,external_identity_id,status,evidence_source,confidence,created_at,updated_at)
SELECT n.id,g.external_identity_id,'confirmed','owner_review_6517',1,now(),now()
FROM cv_new_series n JOIN global_comicvine_series_mappings g ON g.identity_key='identity:comicvine:series:'||n.volume;

UPDATE threads t SET global_series_mapping_id=g.id
FROM cv_new_series n JOIN global_comicvine_series_mappings g ON g.identity_key='identity:comicvine:series:'||n.volume
WHERE t.id=n.id;

-- Exact duplicate destination records stay intact. Do not create another
-- issue if two source records compete for the same destination slot either.
CREATE TEMP TABLE cv_moves ON COMMIT DROP AS
WITH candidates AS (
    SELECT r.*,d.target_id,count(*) OVER (PARTITION BY d.target_id,r.number) AS competing
    FROM cv_move_evidence r JOIN cv_destinations d USING(volume)
    WHERE d.target_id IS NOT NULL AND NOT r.retain_duplicate AND NOT EXISTS (
        SELECT FROM issues i WHERE i.thread_id=d.target_id AND (i.issue_number=r.number OR EXISTS (
            SELECT FROM issue_external_identity_mappings m WHERE m.issue_id=i.id AND m.status='confirmed'
              AND m.external_identity_id=r.identity_id)))
)
SELECT c.*, coalesce((SELECT max(position) FROM issues WHERE thread_id=c.target_id),0)
     + row_number() OVER (PARTITION BY target_id ORDER BY prior_position,issue_id) AS new_position
FROM candidates c WHERE competing=1;

-- Classify every reviewed record before changing any issue or reading history.
-- A repeat is accepted only if the record is already at the reviewed destination
-- with the exact provider link. A newly occupied number is not an approved duplicate.
CREATE TEMP TABLE cv_move_disposition ON COMMIT DROP AS
SELECT r.issue_id, CASE
    WHEN EXISTS (
        SELECT FROM threads target
        LEFT JOIN global_comicvine_series_mappings g ON g.id=target.global_series_mapping_id
        LEFT JOIN external_identities p ON p.id=g.external_identity_id
        WHERE target.id=d.target_id AND target.global_series_mapping_id IS NOT NULL
          AND (g.identity_key, p.provider, p.entity_type, p.external_id)
              IS DISTINCT FROM ('identity:comicvine:series:'||r.volume,'comicvine','series',r.volume)
    ) THEN NULL
    WHEN r.retain_duplicate AND e.issue_id IS NOT NULL AND EXISTS (
        SELECT FROM threads target WHERE target.id=d.target_id
          AND target.global_series_mapping_id IS NOT NULL
    ) AND EXISTS (
        SELECT FROM issues sibling
        JOIN issue_external_identity_mappings claim ON claim.issue_id=sibling.id AND claim.status='confirmed'
        WHERE sibling.thread_id=d.target_id AND sibling.id<>r.issue_id
          AND sibling.status='read' AND sibling.merged_into_issue_id IS NULL
          AND claim.external_identity_id=e.identity_id
    ) THEN 'retained_duplicate'
    WHEN NOT r.retain_duplicate AND m.issue_id IS NOT NULL THEN 'move'
    WHEN NOT r.retain_duplicate AND i.thread_id=d.target_id AND i.status='read'
         AND i.merged_into_issue_id IS NULL AND i.issue_number=provider.metadata_json->>'issue_number'
         AND g.identity_key='identity:comicvine:issue:'||r.cv
         AND parent.identity_key='identity:comicvine:series:'||r.volume
         AND EXISTS (SELECT FROM threads target WHERE target.id=d.target_id
                     AND target.global_series_mapping_id=parent.id)
         AND public.cached_comicvine_volume(provider.metadata_json)=r.volume
         AND EXISTS (
             SELECT FROM issue_external_identity_mappings claim
             WHERE claim.issue_id=r.issue_id AND claim.external_identity_id=provider.id
               AND claim.status='confirmed'
         )
    THEN 'already_moved'
END AS outcome
FROM cv_move_manifest r
LEFT JOIN cv_move_evidence e USING(issue_id)
LEFT JOIN cv_destinations d ON d.volume=r.volume
LEFT JOIN cv_moves m USING(issue_id)
LEFT JOIN issues i ON i.id=r.issue_id
LEFT JOIN global_comicvine_issue_mappings g ON g.id=i.global_issue_mapping_id
LEFT JOIN global_comicvine_series_mappings parent ON parent.id=g.series_mapping_id
LEFT JOIN external_identities provider ON provider.id=g.external_identity_id;

DO $$
DECLARE
    missing integer;
    expected integer;
    matched integer;
BEGIN
    -- Fresh or unrelated installs should never execute this owner repair. The
    -- reviewed V19 provenance also recognizes the target if all V20 evidence drifted.
    IF NOT EXISTS (SELECT FROM cv_move_evidence)
       AND NOT EXISTS (SELECT FROM cv_move_disposition WHERE outcome='already_moved')
       AND NOT EXISTS (
            SELECT FROM global_comicvine_issue_mappings WHERE provenance_source='owner_review_6517'
       )
       AND NOT EXISTS (
            SELECT FROM cv_move_manifest r
            JOIN issues i ON i.id=r.issue_id
            JOIN threads t ON t.id=i.thread_id AND t.user_id=1
            JOIN issue_external_identity_mappings c ON c.issue_id=i.id
            JOIN external_identities e ON e.id=c.external_identity_id
            WHERE e.provider='comicvine' AND e.entity_type='issue' AND e.external_id=r.cv
       ) THEN
        RETURN;
    END IF;

    SELECT count(*),count(outcome),min(issue_id) FILTER (WHERE outcome IS NULL)
    INTO expected,matched,missing FROM cv_move_disposition;
    IF matched <> expected THEN
        RAISE EXCEPTION 'Reviewed ComicVine series moves matched % of % issues; first unmatched issue %',
            matched, expected, missing
            USING HINT = 'Reconcile missing read evidence, conflicting canonical destinations or newly occupied slots before retrying.';
    END IF;
END $$;

-- A reused destination can have confirmed legacy volume evidence without a
-- global series row. Materialize that exact provider parent before a move.
INSERT INTO global_comicvine_series_mappings
    (identity_key, external_identity_id, edition_key, publisher_key, volume_key, status, provenance_source)
SELECT DISTINCT 'identity:comicvine:series:'||m.volume,e.id,
    'series-edition:comicvine:'||m.volume,'',m.volume,'confirmed','owner_review_6517'
FROM cv_moves m JOIN external_identities e
 ON e.provider='comicvine' AND e.entity_type='series' AND e.external_id=m.volume
ON CONFLICT (external_identity_id) DO NOTHING;

UPDATE threads t SET global_series_mapping_id=s.id
FROM cv_moves m JOIN global_comicvine_series_mappings s
 ON s.identity_key='identity:comicvine:series:'||m.volume
WHERE t.id=m.target_id AND t.global_series_mapping_id IS NULL;

INSERT INTO global_comicvine_issue_mappings(identity_key,external_identity_id,edition_key,series_mapping_id,
    publisher_key,volume_key,issue_number_key,status,provenance_source)
SELECT DISTINCT 'identity:comicvine:issue:'||m.cv,m.identity_id,'issue-edition:comicvine:'||m.cv,
       s.id,s.publisher_key,m.volume,m.number,'confirmed','owner_review_6517'
FROM cv_moves m JOIN global_comicvine_series_mappings s ON s.identity_key='identity:comicvine:series:'||m.volume
WHERE NOT EXISTS (SELECT FROM global_comicvine_issue_mappings g WHERE g.external_identity_id=m.identity_id);
UPDATE global_comicvine_issue_mappings g SET series_mapping_id=s.id,updated_at=now()
FROM cv_moves m JOIN global_comicvine_series_mappings s ON s.identity_key='identity:comicvine:series:'||m.volume
WHERE g.external_identity_id=m.identity_id AND g.series_mapping_id IS DISTINCT FROM s.id;
UPDATE issues i SET thread_id=m.target_id,issue_number=m.number,position=m.new_position,global_issue_mapping_id=g.id
FROM cv_moves m JOIN global_comicvine_issue_mappings g ON g.external_identity_id=m.identity_id
WHERE i.id=m.issue_id;

-- Verify the write itself, not just eligibility. A missing global map must
-- roll back the batch rather than report a successful partial repair.
DO $$
DECLARE
    missing integer;
BEGIN
    SELECT min(m.issue_id) INTO missing
    FROM cv_moves m
    WHERE NOT EXISTS (
        SELECT FROM issues i
        JOIN global_comicvine_issue_mappings g ON g.id=i.global_issue_mapping_id
        JOIN global_comicvine_series_mappings p ON p.id=g.series_mapping_id
        JOIN threads t ON t.id=i.thread_id AND t.global_series_mapping_id=p.id
        WHERE i.id=m.issue_id AND i.thread_id=m.target_id AND i.issue_number=m.number
          AND i.status='read' AND g.external_identity_id=m.identity_id
          AND p.identity_key='identity:comicvine:series:'||m.volume
    );
    IF missing IS NOT NULL THEN
        RAISE EXCEPTION 'Reviewed ComicVine move did not commit correctly for issue %', missing;
    END IF;
END $$;

-- History keeps event and issue IDs, time, rating and original Roll selection.
-- The explicit issue reference, and undo's thread reference, follow the issue.
UPDATE events e SET thread_id=m.target_id,issue_number=m.number FROM cv_moves m
WHERE e.issue_id=m.issue_id AND e.thread_id=m.source_id AND e.user_id=1;
UPDATE issue_read_operation_items b SET thread_id=m.target_id,issue_number=m.number FROM cv_moves m
WHERE b.issue_id=m.issue_id AND b.thread_id=m.source_id;

WITH affected(id) AS (SELECT source_id FROM cv_moves UNION SELECT target_id FROM cv_moves),
counts AS (
    SELECT a.id,count(i.id)::int AS total,count(i.id) FILTER (WHERE i.status='unread')::int AS unread
    FROM affected a LEFT JOIN issues i ON i.thread_id=a.id AND i.merged_into_issue_id IS NULL GROUP BY a.id
)
UPDATE threads t SET total_issues=c.total,issues_remaining=c.unread,
    reading_progress=CASE WHEN c.unread=0 THEN 'completed' WHEN c.total=c.unread THEN 'not_started' ELSE 'in_progress' END,
    status=CASE WHEN c.unread=0 AND t.status='active' THEN 'completed' ELSE t.status END,
    next_unread_issue_id=CASE WHEN EXISTS (
        SELECT FROM issues i WHERE i.id=t.next_unread_issue_id AND i.thread_id=t.id
          AND i.status='unread' AND i.merged_into_issue_id IS NULL
    ) THEN t.next_unread_issue_id ELSE (
        SELECT i.id FROM issues i WHERE i.thread_id=t.id AND i.status='unread'
          AND i.merged_into_issue_id IS NULL ORDER BY i.position,i.id LIMIT 1
    ) END
FROM counts c WHERE c.id=t.id;
