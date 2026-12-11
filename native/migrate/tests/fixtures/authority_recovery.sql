INSERT INTO users(id,username,email,password_hash,created_at)
VALUES (1,'reader','reader@example.test','x',now());
INSERT INTO threads(id,user_id,title,format,issues_remaining,queue_position,status,total_issues)
VALUES (3532,1,'The Authority','Comic',0,1,'completed',1),
       (1019076,1,'The Authority','Comic',1,2,'active',1),
       (1019088,1,'The Authority','Comic',1,3,'active',1);
INSERT INTO issues(id,thread_id,issue_number,status,position,read_at,created_at)
VALUES (1000,3532,'1','read',1,now(),now()), (1119159,1019076,'1','unread',1,NULL,now()),
       (1119244,1019088,'1','unread',1,NULL,now());
INSERT INTO external_identities(id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
VALUES (101,'comicvine','series','7499','{}',now(),now()),
       (102,'comicvine','series','11205','{}',now(),now()),
       (103,'comicvine','series','22539','{"publisher_name":"WildStorm"}',now(),now()),
       (201,'comicvine','issue','53619','{"volume_id":"7499","issue_number":"1"}',now(),now()),
       (202,'comicvine','issue','98086','{"volume":{"id":11205},"issue_number":"1"}',now(),now()),
       (203,'comicvine','issue','135224','{"volume_id":22539,"issue_number":"1"}',now(),now());
INSERT INTO thread_external_series_mappings(thread_id,external_identity_id,status,created_at,updated_at)
VALUES (3532,101,'confirmed',now(),now()), (1019076,102,'confirmed',now(),now()),
       (1019088,103,'confirmed',now(),now());
INSERT INTO issue_external_identity_mappings(issue_id,external_identity_id,status,created_at,updated_at,evidence_json)
VALUES (1000,201,'confirmed',now(),now(),'{}'),(1119159,202,'confirmed',now(),now(),'{}'),
       (1119244,203,'confirmed',now(),now(),'{}');
