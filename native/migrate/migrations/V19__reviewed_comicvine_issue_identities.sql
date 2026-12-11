SET LOCAL search_path TO pg_catalog, public;
-- Serialize with owner ComicVine writes before reading the reviewed manifest.
SELECT pg_advisory_xact_lock(699001,1);

-- #6517. Stable owner issue, source thread, display number, expected parent,
-- prior claim, prior global link and verified replacement. Null = unlinked.
CREATE TEMP TABLE cv_reviewed (
    thread_id integer, volume integer, label integer, issue_id integer PRIMARY KEY,
    prior_claim integer, prior_link integer, target integer
) ON COMMIT DROP;
INSERT INTO cv_reviewed VALUES
    (88, 3796, 1, 247, 362856, 362856, 105729),
    (88, 3796, 2, 248, 362888, 362888, 28244),
    (88, 3796, 3, 249, 362889, 362889, 28362),
    (88, 3796, 4, 250, 362890, 362890, 28476),
    (88, 3796, 5, 251, 362891, 362891, 28587),
    (88, 3796, 6, 252, 362892, 362892, 28709),
    (16769, 3796, 2, 99903, 163391, 163391, 28244),
    (16769, 3796, 3, 99904, 254661, 254661, 28362),
    (89, 6625, 1, 194, 134924, 134924, 105356),
    (89, 6625, 2, 195, 138986, 138986, 105357),
    (89, 6625, 3, 196, 139333, 139333, 105358),
    (89, 6625, 4, 197, 141591, 141591, 106704),
    (89, 6625, 5, 198, 143676, 143676, 107575),
    (89, 6625, 6, 199, 149189, 149189, 107576),
    (89, 6625, 7, 200, 151888, 151888, 107577),
    (89, 6625, 8, 201, 155270, 155270, 107578),
    (89, 6625, 9, 202, 153990, 153990, 107579),
    (89, 6625, 10, 203, 155780, 155780, 107562),
    (89, 6625, 11, 204, 158687, 158687, 105373),
    (89, 6625, 12, 205, 161610, 161610, 107580),
    (89, 6625, 13, 206, 165494, 165494, 107581),
    (89, 6625, 14, 207, 168410, 168410, 107582),
    (89, 6625, 15, 208, 172424, 172424, 107603),
    (89, 6625, 16, 209, 179192, 179192, 107604),
    (89, 6625, 17, 210, 184794, 184794, 107605),
    (89, 6625, 18, 211, 190220, 190220, 107606),
    (89, 6625, 19, 212, 193511, 193511, 107607),
    (89, 6625, 20, 213, 198344, 198344, 107608),
    (89, 6625, 21, 214, 202249, 202249, 47285),
    (89, 6625, 22, 215, 211199, 211199, 47286),
    (89, 6625, 23, 216, 216202, 216202, 47287),
    (89, 6625, 24, 217, 220760, 220760, 47288),
    (89, 6625, 25, 218, 227069, 227069, 47289),
    (89, 6625, 26, 219, 231701, 231701, 129518),
    (89, 6625, 27, 220, 235454, 235454, 47290),
    (89, 6625, 28, 221, 240251, 240251, 47291),
    (89, 6625, 29, 222, 246811, 246811, 47292),
    (89, 6625, 30, 223, 250720, 250720, 47293),
    (16955, 4250, 9, 101151, 92145, 92145, 64274),
    (16955, 4250, 11, 101152, 92147, 92147, 64276),
    (16955, 4250, 30, 101153, 114509, 114509, 64293),
    (16955, 4250, 31, 101154, 114510, 114510, 64294),
    (16955, 4250, 32, 101155, 114056, 114056, 64295),
    (16955, 4250, 33, 101156, 114511, 114511, 64296),
    (16955, 4250, 34, 101157, 114517, 114517, 64297),
    (16955, 4250, 35, 101158, 114518, 114518, 64298),
    (16955, 4250, 36, 101159, 114519, 114519, 64299),
    (16955, 4250, 37, 101160, 114390, 114390, 64300),
    (16955, 4250, 38, 101161, 112980, 112980, 64301),
    (16955, 4250, 39, 101162, 113029, 113029, 64302),
    (16955, 4250, 40, 101163, 113030, 113030, 64303),
    (16955, 4250, 41, 101164, 113031, 113031, 64304),
    (16955, 4250, 42, 101165, 106974, 106974, 64305),
    (16955, 4250, 43, 101166, 108240, 108240, 64306),
    (16955, 4250, 44, 101167, 109260, 109260, 64307),
    (16955, 4250, 45, 101168, 108674, 108674, 64308),
    (16955, 4250, 46, 101169, 108678, 108678, 64309),
    (16955, 4250, 47, 101170, 108679, 108679, 64310),
    (16955, 4250, 48, 101171, 108912, 108912, 64311),
    (16955, 4250, 49, 101172, 114553, 114553, 64312),
    (16955, 4250, 50, 101173, 106007, 106007, 64313),
    (16955, 4250, 51, 101174, 106709, 106709, 64314),
    (16955, 4250, 52, 101175, 107595, 107595, 64315),
    (16955, 4250, 53, 101176, 108791, 108791, 64316),
    (16955, 4250, 54, 101177, 110055, 110055, 35695),
    (16955, 4250, 55, 101178, 112001, 112001, 35799),
    (16955, 4250, 56, 101179, 113777, 113777, 35924),
    (16955, 4250, 57, 101180, 114205, 114205, 35958),
    (16955, 4250, 58, 101181, 115414, 115414, 36045),
    (16955, 4250, 59, 101182, 117828, 117828, 36080),
    (16955, 4250, 60, 101183, 119797, 119797, 36167),
    (16955, 4250, 61, 101184, 121051, 121051, 36202),
    (16955, 4250, 62, 101185, 122818, 122818, 36297),
    (16955, 4250, 63, 101186, 125192, 125192, 36417),
    (16882, 5536, 1, 100445, 40582, 105554, 40582),
    (16882, 5536, 2, 100446, 40720, 40720, 40720),
    (16882, 5536, 3, 100447, 40845, 105592, 40845),
    (16882, 5536, 4, 100448, 93543, 93543, 40968),
    (88, 3798, 7, 253, 362893, 362893, 28828),
    (88, 3798, 8, 254, 362894, 362894, 106838),
    (88, 3798, 9, 255, 362864, 362864, 29168),
    (88, 3798, 10, 256, 362865, 362865, 29283),
    (88, 3798, 11, 257, 362866, 362866, 29392),
    (88, 3798, 12, 258, 362867, 362867, 29502),
    (88, 3798, 13, 259, 362868, 362868, 29616),
    (88, 3798, 14, 260, 362869, 362869, 29726),
    (88, 3798, 15, 261, 362870, 362870, 29852),
    (88, 3798, 16, 262, 362871, 362871, 29964),
    (88, 3798, 17, 263, 362872, 362872, 30084),
    (88, 3798, 18, 264, 362873, 362873, 30209),
    (88, 3798, 19, 265, 362895, 362895, 30337),
    (88, 3798, 20, 266, 362896, 362896, 30455),
    (88, 3798, 21, 267, 362897, 362897, 30505),
    (88, 3798, 22, 268, 362874, 362874, 30711),
    (88, 3798, 23, 269, 362875, 362875, 30807),
    (88, 3798, 24, 270, 362876, 362876, 30913),
    (88, 3798, 25, 271, 362898, 362898, 31128),
    (1019076, 11205, 0, 1119158, 98085, 98085, 98085),
    (1019076, 11205, 1, 1119159, 98086, 53619, 98086),
    (1019076, 11205, 2, 1119160, 98087, 53620, 98087),
    (1019076, 11205, 3, 1119161, 98088, 53621, 98088),
    (1019076, 11205, 4, 1119162, 98089, 53622, 98089),
    (1019076, 11205, 5, 1119163, 98090, 53623, 98090),
    (1019076, 11205, 6, 1119164, 98091, 53624, 98091),
    (1019076, 11205, 7, 1119165, 98092, 53625, 98092),
    (1019076, 11205, 8, 1119166, 98093, 53626, 98093),
    (1019076, 11205, 9, 1119167, 98094, 53627, 98094),
    (1019076, 11205, 10, 1119168, 98095, 53628, 98095),
    (1019076, 11205, 11, 1119169, 98096, 53629, 98096),
    (1019076, 11205, 12, 1119170, 98097, 53630, 98097),
    (1019076, 11205, 13, 1119171, 98098, 53631, 98098),
    (1019076, 11205, 14, 1119172, 98099, 53632, 98099),
    (1019088, 22539, 1, 1119244, 135224, 53619, 135224),
    (1019088, 22539, 2, 1119245, 137437, 53620, 137437),
    (1019088, 22539, 3, 1119246, 139701, 53621, 139701),
    (1019088, 22539, 4, 1119247, 141608, 53622, 141608),
    (1019088, 22539, 5, 1119248, 144891, 53623, 144891),
    (1019088, 22539, 6, 1119249, 149835, 53624, 149835),
    (1019088, 22539, 7, 1119250, 151295, 53625, 151295),
    (1019088, 22539, 8, 1119251, 153729, 53626, 153729),
    (1019088, 22539, 9, 1119252, 154435, 53627, 154435),
    (1019088, 22539, 10, 1119253, 156645, 53628, 156645),
    (1019088, 22539, 11, 1119254, 159237, 53629, 159237),
    (1019088, 22539, 12, 1119255, 162556, 53630, 162556),
    (1019088, 22539, 13, 1119256, 166130, 53631, 166130),
    (1019088, 22539, 14, 1119257, 169374, 53632, 169374),
    (1019088, 22539, 15, 1119258, 174960, 53633, 174960),
    (1019088, 22539, 16, 1119259, 181416, 53634, 181416),
    (1019088, 22539, 17, 1119260, 185983, 53635, 185983),
    (1019088, 22539, 18, 1119261, 191202, 53636, 191202),
    (1019088, 22539, 19, 1119262, 195573, 53637, 195573),
    (1019088, 22539, 20, 1119263, 198966, 53638, 198966),
    (1019088, 22539, 21, 1119264, 204617, 53639, 204617),
    (1019088, 22539, 22, 1119265, 212239, 53640, 212239),
    (1019088, 22539, 23, 1119266, 217484, 53641, 217484),
    (1019088, 22539, 24, 1119267, 223424, 53642, 223424),
    (1019088, 22539, 25, 1119268, 227835, 53643, 227835),
    (1019088, 22539, 26, 1119269, 232567, 53644, 232567),
    (1019088, 22539, 27, 1119270, 237537, 53645, 237537),
    (1019088, 22539, 28, 1119271, 241148, 53646, 241148),
    (1019088, 22539, 29, 1119272, 247817, 53647, 247817),
    (98, 4605, 8, 1561, 1080305, 1080305, 35692),
    (98, 4605, 9, 1562, 1086231, 1086231, 106565),
    (98, 4605, 34, 1587, 1053547, 1053547, 65735),
    (98, 4605, 35, 1588, 1058720, 1058720, 65736),
    (305, 2133, 1, 1669, 6694, 1066308, 6694),
    (305, 2133, 2, 1670, 6787, 1069421, 6787),
    (305, 2133, 3, 1671, 6946, 1071609, 6946),
    (305, 2133, 4, 1672, 7032, 1073893, 7032),
    (305, 2133, 5, 1673, 7114, 1077648, 7114),
    (305, 2133, 6, 1674, 7207, 1079283, 7207),
    (305, 2133, 7, 1675, 7310, 1081560, 7310),
    (305, 2133, 8, 1676, 7431, 1089482, 7431),
    (305, 2133, 10, 1678, 7674, 1096477, 7674),
    (305, 2133, 11, 1679, 7782, 700153, 7782),
    (305, 2133, 12, 1680, 7900, 701327, 7900),
    (305, 2133, 13, 1681, 8037, 702477, 8037),
    (305, 2133, 14, 1682, 8170, 703956, 8170),
    (305, 2133, 15, 1683, 8238, 705488, 8238),
    (305, 2133, 16, 1684, 8315, 706426, 8315),
    (305, 2133, 17, 1685, 8375, 707533, 8375),
    (305, 2133, 18, 1686, 8435, 709217, 8435),
    (305, 2133, 19, 1687, 8498, 710699, 8498),
    (305, 2133, 20, 1688, 8553, 711963, 8553),
    (305, 2133, 21, 1689, 8621, 713087, 8621),
    (305, 2133, 22, 1690, 8674, 713870, 8674),
    (8422, 2501, 2, 52394, 29317, 11355, 11355),
    (8422, 2501, 3, 52395, 29433, 11466, 11466),
    (8422, 2501, 4, 52396, 29537, 11578, 11578),
    (8422, 2501, 5, 52397, 29659, 11696, 11696),
    (8422, 2501, 6, 52398, 29776, 11821, 11821),
    (8422, 2501, 1, 52535, 29207, 11255, 11255),
    (16865, 21651, 43, 100366, 130707, 125988, 130707),
    (1021176, 38095, 1, 101804, 254674, 39908, 254674),
    (18978, 162020, 2, 117639, 1100410, NULL, 1100410),
    (18978, 162020, 3, 117640, 1104274, NULL, 1104274),
    (18978, 162020, 4, 117641, 1116913, NULL, 1116913),
    (18996, 137457, 2, 117673, 879253, NULL, 879253);

-- A deployment to a fresh database has no reviewed owner records. Bind each
-- production row to independent local and provider evidence before writing.
CREATE TEMP TABLE cv_targets ON COMMIT DROP AS
SELECT r.*, target.id AS target_identity, parent.id AS parent_identity,
       prior.id AS prior_identity
FROM cv_reviewed r JOIN issues i ON i.id = r.issue_id AND i.issue_number = r.label::text
JOIN threads t ON t.id = i.thread_id AND t.id = r.thread_id AND t.user_id = 1
JOIN external_identities prior ON prior.external_id = r.prior_claim::text
 AND prior.provider = 'comicvine' AND prior.entity_type = 'issue'
JOIN issue_external_identity_mappings claim ON claim.issue_id = i.id
 AND claim.external_identity_id = prior.id AND claim.status IN ('confirmed','rejected')
JOIN external_identities target ON target.provider = 'comicvine' AND target.entity_type = 'issue'
 AND target.external_id = r.target::text AND target.metadata_json->>'issue_number' = r.label::text
 AND public.cached_comicvine_volume(target.metadata_json) = r.volume::text
JOIN external_identities parent ON parent.provider = 'comicvine' AND parent.entity_type = 'series'
 AND parent.external_id = r.volume::text
LEFT JOIN global_comicvine_issue_mappings current_link ON current_link.id = i.global_issue_mapping_id
WHERE current_link.identity_key IS NOT DISTINCT FROM ('identity:comicvine:issue:' || r.prior_link)
   OR current_link.external_identity_id = target.id;

DO $$
DECLARE
    matched integer;
    expected integer;
    first_unmatched integer;
BEGIN
    -- A blank or unrelated installation is not this reviewed collection.
    -- Recognize it by stable owner issue and historical provider evidence,
    -- not by the original thread: that is one of the values that may drift.
    IF NOT EXISTS (
        SELECT FROM cv_reviewed r
        JOIN issues i ON i.id = r.issue_id
        JOIN threads t ON t.id = i.thread_id AND t.user_id = 1
        JOIN issue_external_identity_mappings claim ON claim.issue_id = i.id
        JOIN external_identities e ON e.id = claim.external_identity_id
        WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
          AND e.external_id = r.prior_claim::text
    ) THEN
        RETURN;
    END IF;

    SELECT count(*) INTO matched FROM cv_targets;
    SELECT count(*) INTO expected FROM cv_reviewed;
    IF matched <> expected THEN
        SELECT min(r.issue_id) INTO first_unmatched
        FROM cv_reviewed r
        WHERE NOT EXISTS (SELECT FROM cv_targets v WHERE v.issue_id = r.issue_id);
        RAISE EXCEPTION 'Reviewed ComicVine recovery matched % of % issues; first unmatched issue %',
            matched, expected, first_unmatched
            USING HINT = 'Reconcile the reviewed manifest against the current collection before retrying.';
    END IF;
END $$;

INSERT INTO global_comicvine_series_mappings
    (identity_key, external_identity_id, edition_key, publisher_key, volume_key, provenance_source)
SELECT DISTINCT 'identity:comicvine:series:' || t.volume, e.id,
       'series-edition:comicvine:' || t.volume,
       public.normalize_comicvine_title(coalesce(e.metadata_json->>'publisher_name', e.metadata_json->>'publisher', '')),
       t.volume::text, 'verified_provider_parent'
FROM cv_targets t JOIN external_identities e ON e.id = t.parent_identity
WHERE NOT EXISTS (SELECT FROM global_comicvine_series_mappings s WHERE s.external_identity_id = e.id);

INSERT INTO global_comicvine_issue_mappings
    (identity_key, external_identity_id, edition_key, series_mapping_id, publisher_key,
     volume_key, issue_number_key, status, provenance_source)
SELECT DISTINCT 'identity:comicvine:issue:' || t.target, t.target_identity,
       'issue-edition:comicvine:' || t.target, s.id, s.publisher_key, t.volume::text,
       t.label::text, 'confirmed', 'owner_review_6517'
FROM cv_targets t JOIN global_comicvine_series_mappings s ON s.external_identity_id = t.parent_identity
WHERE NOT EXISTS (SELECT FROM global_comicvine_issue_mappings g WHERE g.external_identity_id=t.target_identity);

UPDATE global_comicvine_issue_mappings g SET series_mapping_id=s.id, status='confirmed', updated_at=now()
FROM cv_targets t JOIN global_comicvine_series_mappings s ON s.external_identity_id=t.parent_identity
WHERE g.external_identity_id=t.target_identity AND (g.series_mapping_id, g.status) IS DISTINCT FROM (s.id, 'confirmed'::varchar);

UPDATE issues i SET global_issue_mapping_id=g.id
FROM cv_targets t JOIN global_comicvine_issue_mappings g ON g.external_identity_id=t.target_identity
WHERE i.id=t.issue_id AND i.global_issue_mapping_id IS DISTINCT FROM g.id;

-- Keep original evidence and PKs, including the rows carrying stale confirmations.
UPDATE issue_external_identity_mappings m SET status='rejected', updated_at=now(),
    rejection_reason='Owner-reviewed provider correction #6517'
FROM cv_targets t WHERE m.issue_id=t.issue_id AND m.external_identity_id=t.prior_identity
  AND t.prior_identity <> t.target_identity AND m.status='confirmed';

INSERT INTO issue_external_identity_mappings
    (issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
SELECT t.issue_id,t.target_identity,'confirmed','owner_review_6517',1,now(),now(),'{}'::json
FROM cv_targets t WHERE NOT EXISTS (
    SELECT FROM issue_external_identity_mappings m WHERE m.issue_id=t.issue_id AND m.external_identity_id=t.target_identity
);
UPDATE issue_external_identity_mappings m SET status='confirmed', updated_at=now(), rejection_reason=NULL
FROM cv_targets t WHERE m.issue_id=t.issue_id AND m.external_identity_id=t.target_identity AND m.status<>'confirmed';

-- Bind the approved publishing runs through verified issue evidence. Other
-- threads of the same title (including Wolverine thread 86) keep their history.
CREATE TEMP TABLE cv_run_manifest (
    thread_id int PRIMARY KEY, volume int NOT NULL, prior int, year int
) ON COMMIT DROP;
INSERT INTO cv_run_manifest VALUES
    (3532,7499,7499,1999),(1019076,11205,11205,2003),(1019088,22539,22539,2008),
    (89,6625,22470,NULL),(16955,4250,10809,NULL),(16882,5536,NULL,NULL);

CREATE TEMP TABLE cv_runs ON COMMIT DROP AS
SELECT t.id AS thread_id, s.id AS series_id, s.external_identity_id, r.volume, r.prior, r.year
FROM cv_run_manifest r
JOIN threads t ON t.id=r.thread_id AND t.user_id=1
JOIN global_comicvine_series_mappings s ON s.identity_key='identity:comicvine:series:' || r.volume
JOIN external_identities p ON p.id=s.external_identity_id AND p.provider='comicvine'
 AND p.entity_type='series' AND p.external_id=r.volume::text
WHERE EXISTS (SELECT FROM cv_targets v WHERE v.thread_id=t.id AND v.volume=r.volume)
   OR (t.id=3532 AND EXISTS (SELECT FROM cv_targets)
       AND EXISTS (
           SELECT FROM thread_external_series_mappings m WHERE m.thread_id=t.id
           AND m.external_identity_id=s.external_identity_id AND m.status='confirmed'));

DO $$
DECLARE
    missing_thread int;
    missing_volume int;
BEGIN
    IF NOT EXISTS (SELECT FROM cv_targets) THEN RETURN; END IF;
    SELECT r.thread_id,r.volume INTO missing_thread,missing_volume
    FROM cv_run_manifest r
    WHERE NOT EXISTS (SELECT FROM cv_runs c WHERE c.thread_id=r.thread_id AND c.volume=r.volume)
    ORDER BY r.thread_id LIMIT 1;
    IF missing_thread IS NOT NULL THEN
        RAISE EXCEPTION 'Reviewed ComicVine series binding missing for thread % (volume %)', missing_thread, missing_volume
            USING HINT = 'Verify the approved series evidence before retrying.';
    END IF;
END $$;

UPDATE thread_external_series_mappings m SET status='rejected', updated_at=now()
FROM cv_runs r JOIN external_identities e ON e.provider='comicvine' AND e.entity_type='series'
 AND e.external_id=r.prior::text
WHERE m.thread_id=r.thread_id AND m.external_identity_id=e.id AND m.status='confirmed' AND r.prior<>r.volume;

INSERT INTO thread_external_series_mappings(thread_id,external_identity_id,status,evidence_source,confidence,created_at,updated_at)
SELECT r.thread_id,r.external_identity_id,'confirmed','owner_review_6517',1,now(),now()
FROM cv_runs r WHERE NOT EXISTS (SELECT FROM thread_external_series_mappings m
    WHERE m.thread_id=r.thread_id AND m.external_identity_id=r.external_identity_id);
UPDATE thread_external_series_mappings m SET status='confirmed',updated_at=now()
FROM cv_runs r WHERE m.thread_id=r.thread_id AND m.external_identity_id=r.external_identity_id AND m.status<>'confirmed';
UPDATE global_comicvine_series_mappings s SET status='confirmed',updated_at=now()
FROM cv_runs r WHERE s.id=r.series_id AND s.status<>'confirmed';
UPDATE threads t SET global_series_mapping_id=r.series_id
FROM cv_runs r WHERE t.id=r.thread_id AND t.global_series_mapping_id IS DISTINCT FROM r.series_id;
UPDATE threads t SET title='The Authority (' || r.year || ')'
FROM cv_runs r WHERE r.year IS NOT NULL AND r.thread_id=t.id AND t.title='The Authority';
