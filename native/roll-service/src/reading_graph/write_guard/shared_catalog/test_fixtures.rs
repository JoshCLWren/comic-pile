//! Disposable fixtures for the cross-reader metadata guards.

pub(crate) async fn seed_cross_reader_volume_cycle(client: &tokio_postgres::Client) {
    client.batch_execute(
        "INSERT INTO users (id,username,created_at,is_admin)
            VALUES (1,'affected-reader',NOW(),false),(2,'catalog-actor',NOW(),false);
         INSERT INTO threads (id,user_id,title,status,issues_remaining,total_issues,queue_position,created_at)
            VALUES (11,1,'Other reader A','active',1,1,1,NOW()),
                   (12,1,'Other reader B','active',1,1,2,NOW()),
                   (21,2,'Actor thread','active',1,1,1,NOW());
         INSERT INTO issues (id,thread_id,issue_number,position,status,created_at)
            VALUES (101,11,'1',1,'unread',NOW()),(102,12,'1',1,'unread',NOW()),
                   (201,21,'1',1,'unread',NOW());
         INSERT INTO external_identities (id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
            VALUES (111,'comicvine','issue','2021','{\"volume\":{\"id\":9001}}'::json,NOW(),NOW());
         INSERT INTO issue_external_identity_mappings
            (issue_id,external_identity_id,status,confidence,created_at,updated_at,evidence_json)
            VALUES (102,111,'confirmed',1.0,NOW(),NOW(),'{}'::json);
         INSERT INTO collection_exclusions (user_id,provider,external_volume_id,created_at)
            VALUES (1,'comicvine','9001',NOW());
         INSERT INTO custom_cbl_lists (id,user_id,name,mode,created_at,updated_at)
            VALUES (13,1,'Private reader order','strict',NOW(),NOW());
         INSERT INTO custom_cbl_entries (list_id,issue_id,position,created_at)
            VALUES (13,101,0,NOW()),(13,102,1,NOW());
         INSERT INTO dependencies (source_issue_id,target_issue_id,origin,created_at)
            VALUES (102,101,'reader',NOW());",
    )
    .await
    .expect("seed shared issue and a safe graph while the old volume is excluded");
}
