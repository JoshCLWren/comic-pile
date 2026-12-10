#![allow(clippy::unwrap_used, clippy::expect_used)]
#[allow(dead_code)]
mod comicvine_v2_support;
use comicvine_v2_support::*;
use serde_json::json;

#[tokio::test]
async fn tmp_unauth() {
    let (state, token, csrf, user_id, _guard) = setup_user("tmpauth").await;
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Volume").await;
    let i = issue(&conn, t, "1", 1).await;
    // seed external identity 9999
    let ident: i32 = conn.query_one(
        "INSERT INTO external_identities (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) VALUES ('comicvine','issue','9999','u','{}'::json,NOW(),NOW()) RETURNING id",
        &[]).await.unwrap().get(0);
    // seed global mapping confirmed trusted
    conn.execute(
        "INSERT INTO global_comicvine_issue_mappings (identity_key, external_identity_id, edition_key, publisher_key, volume_key, issue_number_key, status, provenance_source, confidence, evidence_json, created_at, updated_at) VALUES ($1,$2,$3,'','','1','confirmed','backfill',1.0,'{}'::jsonb,NOW(),NOW())",
        &[&"identity:comicvine:issue:9999".to_string(), &ident, &"issue-edition::volume:1".to_string()]).await.unwrap();
    // replace to 2222 -> should 403 (no personal confirmed mapping)

    let rpath = format!("/api/v2/comicvine/issues/{i}/identity:replace");
    let (rs, rb) = send(&state, call("POST", &rpath, &token, &csrf, Some(json!({"comicvine_issue_id": 2222, "reason": "x"})))).await;
    println!("replace status {:?} body {:?}", rs, rb);
}
