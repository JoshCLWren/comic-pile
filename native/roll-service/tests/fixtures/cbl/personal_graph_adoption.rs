//! The signed-in source commit must reject an authored cycle even without
//! a prior preview. The failed update cannot replace the last good receipt.
use super::*;

#[tokio::test]
async fn source_commit_preserves_personal_graph_and_receipt_on_cycle() {
    let (state, _guard) = database().await;
    let (token, csrf) = register_and_login(&state, "personal-graph-commit").await;
    let owner = user_id_for(&state, "personal-graph-commit").await;
    let conn = db::checkout(&state).await.unwrap();
    seed_source(&conn, 722701, "hash", "revision", "DC/Test/Graph.cbl").await;
    conn.batch_execute(&format!(
        r#"INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
           VALUES (722710,{owner},'Shared Series',1,1,'active',1,'not_started',NOW()),
                  (722711,{owner},'New Series',1,2,'active',1,'not_started',NOW());
           INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
           VALUES (722720,722710,'1','unread',NOW(),1),(722721,722711,'1','unread',NOW(),1);
           INSERT INTO thread_external_series_mappings (thread_id,external_identity_id,status,evidence_source,created_at,updated_at)
           VALUES (722710,722702,'confirmed','test',NOW(),NOW());
           INSERT INTO issue_external_identity_mappings (issue_id,external_identity_id,status,evidence_source,evidence_json,created_at,updated_at)
           VALUES (722720,722701,'confirmed','test','{{}}'::json,NOW(),NOW()),
                  (722721,722703,'confirmed','test','{{}}'::json,NOW(),NOW());
           INSERT INTO dependencies (source_issue_id,target_issue_id,origin,created_at)
           VALUES (722721,722720,'reader',NOW());"#
    )).await.unwrap();
    let url = "/api/v2/reading-lists/722701/adoption-commits";
    let first_request = adoption_body("hash", "revision", "first", true);
    let (status, first) = authed_json(
        &state,
        "POST",
        url,
        &token,
        &csrf,
        Some(first_request.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let list_id = first["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let definition = definition_id_for_list(&conn, list_id).await.unwrap();
    conn.execute(
        "UPDATE global_cbl_definitions SET mode = 'loose' WHERE id = $1",
        &[&definition],
    )
    .await
    .unwrap();
    let path = format!("/api/v2/reading-lists/{list_id}");
    let (status, before) = authed_json(&state, "GET", &path, &token, &csrf, None).await;
    assert_eq!(status, StatusCode::OK, "{before}");
    assert_eq!(before["mode"], "strict");
    assert_eq!(before["issue_count"], 1);
    let mut update = adoption_body("hash", "revision", "second", false);
    update["list_version"] = first["list_version"].clone();
    let mut unsupported = update.clone();
    unsupported["overlap_decisions"] =
        json!([{"overlap_id":"overlap-new","choice":"continue_series"}]);
    let (status, refusal) =
        authed_json(&state, "POST", url, &token, &csrf, Some(unsupported)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refusal}");
    assert!(refusal["detail"]["message"]
        .as_str()
        .unwrap()
        .contains("saved Reading List"));
    let (status, error) = authed_json(&state, "POST", url, &token, &csrf, Some(update)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["detail"]["code"], "reading_constraint_cycle");
    let (status, after) = authed_json(&state, "GET", &path, &token, &csrf, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after, before);
    let (status, replay) =
        authed_json(&state, "POST", url, &token, &csrf, Some(first_request)).await;
    assert_eq!(status, StatusCode::CREATED, "{replay}");
    assert_eq!(replay, first);
}
