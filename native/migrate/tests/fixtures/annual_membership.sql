INSERT INTO users(id,username,email,password_hash,created_at)
VALUES (1,'reader','reader@example.test','x',now());
INSERT INTO threads(id,user_id,title,format,issues_remaining,queue_position,status,total_issues,created_at)
VALUES (185,1,'Alpha Flight','Comic',0,1,'completed',1,now()),
       (1021194,1,'Alpha Flight Annual (1986)','Comic',1,2,'active',1,now()),
       (16899,1,'The Maxx','Comic',0,3,'completed',1,now());
INSERT INTO issues(id,thread_id,issue_number,status,position,read_at,created_at)
VALUES (22873,185,'Annual 1','read',1,now(),now()),(1138007,1021194,'2','unread',1,NULL,now()),
       (100546,16899,'½','read',1,now(),now());
UPDATE threads SET next_unread_issue_id=1138007 WHERE id=1021194;
INSERT INTO external_identities(id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
VALUES (8000101,'comicvine','series','3623','{}',now(),now()),
       (8000201,'comicvine','issue','26258','{"volume_id":"3623","issue_number":"1"}',now(),now()),
       (8000202,'comicvine','issue','170912','{"volume":{"id":62790},"issue_number":"½"}',now(),now());
INSERT INTO thread_external_series_mappings(thread_id,external_identity_id,status,created_at,updated_at)
VALUES (1021194,8000101,'confirmed',now(),now());
INSERT INTO issue_external_identity_mappings(issue_id,external_identity_id,status,created_at,updated_at,evidence_json)
VALUES (22873,8000201,'confirmed',now(),now(),'{}'),(100546,8000202,'confirmed',now(),now(),'{}');
INSERT INTO events(id,type,thread_id,issue_id,issue_number,rating,user_id,timestamp)
VALUES (77,'rate',185,22873,'Annual 1',4.5,1,'2022-02-02T12:00:00Z');

-- Both copies carry the same exact Starman Annual #2 identity.
INSERT INTO threads(id,user_id,title,format,issues_remaining,queue_position,status,total_issues,created_at)
VALUES (180,1,'Starman','Comic',1,4,'active',2,now()),
       (1021198,1,'Starman Annual','Comic',0,5,'completed',1,now());
INSERT INTO issues(id,thread_id,issue_number,status,position,read_at,created_at)
VALUES (101797,180,'Annual 2','read',1,now(),now()),
       (1999990,1021198,'2','read',1,now(),now()),
       (1999991,180,'3','unread',2,NULL,now());
INSERT INTO external_identities(id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
VALUES (8000102,'comicvine','series','5765','{}',now(),now()),
       (8000203,'comicvine','issue','78395','{"volume_id":"5765","issue_number":"2"}',now(),now());
INSERT INTO thread_external_series_mappings(thread_id,external_identity_id,status,created_at,updated_at)
VALUES (1021198,8000102,'confirmed',now(),now());
INSERT INTO issue_external_identity_mappings(issue_id,external_identity_id,status,created_at,updated_at,evidence_json)
VALUES (101797,8000203,'confirmed',now(),now(),'{}'),(1999990,8000203,'confirmed',now(),now(),'{}');
INSERT INTO events(id,type,thread_id,issue_id,issue_number,rating,user_id,timestamp)
VALUES (78,'rate',180,101797,'Annual 2',4,1,'2022-02-02T12:00:00Z'),
       (79,'rate',1021198,1999990,'2',5,1,'2022-02-03T12:00:00Z');
INSERT INTO custom_cbl_lists(id,user_id,name,created_at,updated_at)
VALUES (100,1,'Unread order fixture',now(),now());
INSERT INTO custom_cbl_entries(id,list_id,issue_id,position,created_at)
VALUES (100,100,1999991,1,now()),(101,100,22873,2,now()),(102,100,1138007,3,now());
