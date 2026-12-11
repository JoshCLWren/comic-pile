-- Production-derived IDs, titles, statuses and shared confirmed provider claim.
INSERT INTO users(id,username,email,password_hash,created_at)
VALUES (1,'reader','reader@example.test','x',now());
INSERT INTO threads(id,user_id,title,format,issues_remaining,queue_position,status,total_issues)
VALUES (16752,1,'Hellboy: The Whittier Legacy (2010)','Comic',0,1,'completed',1),
       (18997,1,'Hellboy and the B.P.R.D.: Old Man Whittier','Comic',1,2,'active',1);
INSERT INTO issues(id,thread_id,issue_number,status,position,read_at,created_at)
VALUES (99851,16752,'1','read',1,'2026-09-20T03:17:17Z',now()),
       (117674,18997,'1','unread',1,NULL,now());
INSERT INTO external_identities(id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
VALUES (22569,'comicvine','issue','934763','{"volume":{"id":143914,"name":"Hellboy and the B.P.R.D.: Old Man Whittier"},"issue_number":"1"}',now(),now()),
       (22570,'comicvine','series','143914','{}',now(),now());
INSERT INTO global_comicvine_issue_mappings(id,identity_key,external_identity_id,edition_key,publisher_key,volume_key,issue_number_key,status,provenance_source)
VALUES (3347,'identity:comicvine:issue:934763',22569,'fixture-whittier','dark horse','143914','1','confirmed','test');
UPDATE issues SET global_issue_mapping_id=3347;
INSERT INTO issue_external_identity_mappings(id,issue_id,external_identity_id,status,created_at,updated_at,evidence_json)
VALUES (16114,99851,22569,'confirmed',now(),now(),'{"thread_id":16752,"volume_id":143914,"issue_label":"1"}'),
       (1036856,117674,22569,'confirmed',now(),now(),'{}');

INSERT INTO events(id,type,user_id,thread_id,issue_id,rating,timestamp)
VALUES(1,'read',1,16752,99851,4.5,'2026-09-20T03:17:17Z');
INSERT INTO custom_cbl_lists(id,user_id,name,created_at,updated_at) VALUES(1,1,'Whittier regression',now(),now());
INSERT INTO custom_cbl_entries(id,list_id,issue_id,position,created_at)
VALUES(1,1,99851,4,now()),(2,1,117674,9,now());
