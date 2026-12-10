#![allow(clippy::unwrap_used, clippy::expect_used)]
#[allow(dead_code)]
mod comicvine_v2_support;
use comicvine_v2_support::*;
use serde_json::json;

#[tokio::test]
async fn tmp_replace_remove() {
    let (state, token, csrf, user_id, _guard) = setup_user("tmpgw2").await;
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Volume").await;
    let i = issue(&conn, t, "1", 1).await;
    let path = format!("/api/v2/comicvine/issues/{i}/identity:confirm");
    send(&state, call("POST", &path, &token, &csrf, Some(json!({"comicvine_issue_id": 1111})))).await;
    // replace
    let rpath = format!("/api/v2/comicvine/issues/{i}/identity:replace");
    let (rs, rb) = send(&state, call("POST", &rpath, &token, &csrf, Some(json!({"comicvine_issue_id": 2222, "reason": "x"})))).await;
    println!("replace status {:?} body cv {:?}", rs, rb["comicvine_issue_id"]);
    let ext: Option<i32> = conn.query_one("SELECT external_identity_id FROM global_comicvine_issue_mappings LIMIT 1", &[]).await.unwrap().get(0);
    println!("global external_identity_id now {:?}", ext);
    let conflicts: i64 = conn.query_one("SELECT count(*) FROM global_comicvine_mapping_conflicts", &[]).await.unwrap().get(0);
    println!("conflicts {}", conflicts);
    // remove
    let dpath = format!("/api/v2/comicvine/issues/{i}/identity");
    let (ds, db) = send(&state, call("DELETE", &dpath, &token, &csrf, None)).await;
    println!("remove status {:?} body cv {:?}", ds, db["comicvine_issue_id"]);
    let gstatus: Option<String> = conn.query_opt("SELECT status FROM global_comicvine_issue_mappings LIMIT 1", &[]).await.unwrap().map(|r| r.get(0));
    println!("global status after remove {:?}", gstatus);
    let refid: Option<i32> = conn.query_one("SELECT global_issue_mapping_id FROM issues WHERE id=$1", &[&i]).await.unwrap().get(0);
    println!("issue global ref after remove {:?}", refid);
}
