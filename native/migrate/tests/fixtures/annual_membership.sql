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
VALUES (101,'comicvine','series','3623','{}',now(),now()),
       (201,'comicvine','issue','26258','{"volume_id":"3623","issue_number":"1"}',now(),now()),
       (202,'comicvine','issue','170912','{"volume":{"id":62790},"issue_number":"½"}',now(),now());
INSERT INTO thread_external_series_mappings(thread_id,external_identity_id,status,created_at,updated_at)
VALUES (1021194,101,'confirmed',now(),now());
INSERT INTO issue_external_identity_mappings(issue_id,external_identity_id,status,created_at,updated_at,evidence_json)
VALUES (22873,201,'confirmed',now(),now(),'{}'),(100546,202,'confirmed',now(),now(),'{}');
INSERT INTO events(id,type,thread_id,issue_id,issue_number,rating,user_id,timestamp)
VALUES (77,'rate',185,22873,'Annual 1',4.5,1,'2022-02-02T12:00:00Z');
