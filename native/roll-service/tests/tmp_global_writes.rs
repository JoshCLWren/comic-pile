#![allow(clippy::unwrap_used, clippy::expect_used)]
#[allow(dead_code)]
mod comicvine_v2_support;
use comicvine_v2_support::*;
use axum::http::StatusCode;
use serde_json::json;

#[tokio::test]
async fn tmp_confirm_global() {
    let (state, token, csrf, user_id, _guard) = setup_user("tmpgw").await;
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Volume").await;
    let i = issue(&conn, t, "1", 1).await;
    // confirm
    let (status, body) = send(&state, call("POST", &format!("/api/v2/comicvine/issues/{i}/identity:confirm"), &token, &csrf, Some(json!({"comicvine_issue_id": 1111}))).await;
    println!("confirm status {:?} body {:?}", status, body);
    let gcount: i64 = conn.query_one("SELECT count(*) FROM global_comicvine_issue_mappings", &[]).await.unwrap().get(0);
    println!("global count {}", gcount);
    let status_row: Option<String> = conn.query_opt("SELECT status FROM global_comicvine_issue_mappings LIMIT 1", &[]).await.unwrap().map(|r| r.get(0));
    println!("global status {:?}", status_row);
}
