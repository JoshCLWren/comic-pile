use super::*;
use crate::reading_graph::write_guard::shared_catalog::test_fixtures;
use axum::http::StatusCode;

#[tokio::test]
async fn series_link_cannot_remove_overlap_and_commit_a_cycle() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let mut conn = db::checkout(&state).await.expect("fixture connection");
    conn.batch_execute(
        "INSERT INTO users (id,username,created_at,is_admin,can_edit_comicvine) VALUES (1,'catalog-guard',NOW(),true,true);
         INSERT INTO threads (id,user_id,title,status,issues_remaining,total_issues,queue_position,created_at)
            VALUES (11,1,'Wait', 'active',1,1,1,NOW()), (12,1,'Continue','active',1,1,2,NOW());
         INSERT INTO issues (id,thread_id,issue_number,position,status,created_at)
            VALUES (101,11,'1',1,'unread',NOW()), (201,12,'1',1,'unread',NOW());
         INSERT INTO external_identities (id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
            VALUES (111,'comicvine','series','1001','{}'::json,NOW(),NOW()),
                   (112,'comicvine','series','1002','{}'::json,NOW(),NOW());
         INSERT INTO thread_external_series_mappings
            (thread_id,external_identity_id,status,created_at,updated_at)
            VALUES (11,111,'confirmed',NOW(),NOW()),(12,112,'confirmed',NOW(),NOW());
         INSERT INTO custom_cbl_lists (id,user_id,name,mode,created_at,updated_at)
            VALUES (13,1,'Overlap order','strict',NOW(),NOW());
         INSERT INTO custom_cbl_entries (list_id,issue_id,position,created_at)
            VALUES (13,101,0,NOW()),(13,201,1,NOW());
         INSERT INTO custom_cbl_overlap_decisions
            (user_id,list_id,continuing_external_identity_id,waiting_external_identity_id,created_at,updated_at)
            VALUES (1,13,112,111,NOW(),NOW());
         INSERT INTO dependencies (source_issue_id,target_issue_id,origin,created_at)
            VALUES (201,101,'reader',NOW());"
    ).await.expect("seed valid graph with reverse explicit prerequisite and approved overlap");
    let user = AuthenticatedUser::from_id(1);
    let approved = [serde_json::json!({
        "row_id":"issue:201", "issue_id":201, "issue_number":"1", "thread_id":12,
        "provider":"comicvine", "external_id":"2021", "classification":"safe_exact_match",
    })];

    let tx = conn.transaction().await.expect("verify seed graph");
    let before = crate::option_inputs::load_validated_contained_in_transaction(&tx, user)
        .await
        .expect("canonical stored graph");
    assert!(before.graph_problem().is_none());
    assert!(
        before_overlap_volume_change(&tx, user, &approved, "comicvine", "1002")
            .await
            .expect("already confirmed series requires no graph load")
            .is_none()
    );
    tx.rollback().await.expect("finish read transaction");

    let snapshot = "SELECT jsonb_build_array(
        (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM external_identities e),
        (SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM thread_external_series_mappings m),
        (SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM issue_external_identity_mappings m),
        (SELECT jsonb_agg(to_jsonb(d) ORDER BY id) FROM custom_cbl_overlap_decisions d),
        (SELECT jsonb_agg(to_jsonb(r) ORDER BY id) FROM catalog_commit_receipts r)
    )::text";
    let state_before: String = conn.query_one(snapshot, &[]).await.expect("before").get(0);
    let result = persist_commit_series_mapping_handler(
        &mut conn,
        1,
        &approved,
        "comicvine",
        "1003",
        "catalog-cycle",
        "catalog-cycle-fingerprint",
        &approved,
        None,
        &[],
        "catalog-cycle",
    )
    .await;
    let Err(error) = result else {
        panic!("ambiguous volume reintroduced strict A -> B")
    };
    assert_eq!(error.status(), StatusCode::CONFLICT, "{}", error.detail());
    assert!(
        error.detail().contains("Overlap order"),
        "{}",
        error.detail()
    );
    let state_after: String = conn.query_one(snapshot, &[]).await.expect("after").get(0);
    assert_eq!(
        state_after, state_before,
        "the catalog mutation and receipt must roll back together"
    );
}

const SHARED_CATALOG_SNAPSHOT: &str = "SELECT jsonb_build_array(
    (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM external_identities e),
    (SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM issue_external_identity_mappings m),
    (SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM thread_external_series_mappings m),
    (SELECT jsonb_agg(to_jsonb(l) ORDER BY id) FROM custom_cbl_lists l),
    (SELECT jsonb_agg(to_jsonb(i) ORDER BY id) FROM issues i),
    (SELECT jsonb_agg(to_jsonb(r) ORDER BY id) FROM catalog_commit_receipts r)
)::text";

#[tokio::test]
async fn shared_volume_change_rejects_another_readers_new_cycle_then_commits_when_safe() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let mut conn = db::checkout(&state).await.expect("fixture connection");
    test_fixtures::seed_cross_reader_volume_cycle(&conn).await;
    let reader = AuthenticatedUser::from_id(1);
    let probe = conn.transaction().await.expect("open graph probe");
    let baseline = crate::option_inputs::load_validated_contained_in_transaction(&probe, reader)
        .await
        .expect("load baseline");
    assert!(baseline.inputs().excluded_issue_ids.contains(&102));
    assert!(
        baseline.graph_problem().is_none(),
        "{:?}",
        baseline.graph_problem()
    );
    probe.rollback().await.expect("close graph probe");

    let approved = [serde_json::json!({
        "row_id": "issue:201", "issue_id": 201, "issue_number": "1", "thread_id": 21,
        "provider": "comicvine", "external_id": "2021", "classification": "safe_exact_match",
        "_provider_metadata": {"volume": {"id": 9002}, "issue_number": "1"}
    })];
    let prior: String = conn
        .query_one(SHARED_CATALOG_SNAPSHOT, &[])
        .await
        .unwrap()
        .get(0);
    let result = persist_commit_series_mapping_handler(
        &mut conn,
        2,
        &approved,
        "comicvine",
        "9002",
        "shared-volume",
        "shared-volume-fingerprint",
        &approved,
        None,
        &[],
        "shared-volume",
    )
    .await;
    let Err(error) = result else {
        panic!("the new volume exposed the other reader's opposing prerequisite");
    };
    assert_eq!(error.status(), StatusCode::CONFLICT, "{}", error.detail());
    assert!(error.detail().contains("another reading graph"));
    assert!(!error.detail().contains("Private reader order"));
    let unchanged: String = conn
        .query_one(SHARED_CATALOG_SNAPSHOT, &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        unchanged, prior,
        "no shared, reader, or receipt writes may escape"
    );

    conn.execute(
        "DELETE FROM dependencies WHERE source_issue_id = 102 AND target_issue_id = 101",
        &[],
    )
    .await
    .expect("remove the opposing prerequisite in the fixture");
    let committed = persist_commit_series_mapping_handler(
        &mut conn,
        2,
        &approved,
        "comicvine",
        "9002",
        "shared-volume",
        "shared-volume-fingerprint",
        &approved,
        None,
        &[],
        "shared-volume",
    )
    .await
    .expect("same catalog write is safe once the conflict is removed");
    assert_eq!(committed.confirmed_issue_ids, [201]);
    let probe = conn.transaction().await.expect("open final graph probe");
    let after = crate::option_inputs::load_validated_contained_in_transaction(&probe, reader)
        .await
        .expect("load committed graph");
    assert!(!after.inputs().excluded_issue_ids.contains(&102));
    assert!(after.graph_problem().is_none());
    probe.rollback().await.expect("close graph probe");
}
