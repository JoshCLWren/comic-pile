-- A name is source-derived only for an actual adoption whose name still matches.
(SELECT c.name
 FROM (
     SELECT sl.cbl_source_list_id AS source_id FROM custom_cbl_source_links sl
     WHERE sl.user_id = l.user_id AND sl.custom_cbl_list_id = l.id
     UNION ALL
     SELECT d.source_cbl_source_list_id FROM global_cbl_definition_adoptions a
     JOIN global_cbl_definitions d ON d.id = a.definition_id
     WHERE a.user_id = l.user_id AND a.custom_cbl_list_id = l.id
 ) origin
 JOIN cbl_source_lists c ON c.id = origin.source_id
 WHERE c.name = l.name
 LIMIT 1)
