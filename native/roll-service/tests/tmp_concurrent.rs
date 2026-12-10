#![allow(clippy::unwrap_used, clippy::expect_used)]
#[allow(dead_code)]
mod comicvine_v2_support;
use comicvine_v2_support::*;
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn tmp_concurrent_confirms() {
    let (state, token1, csrf1, user1, _guard) = setup_user("tmpcc").await;
    // register second user
    let (token2, csrf2, user2) = register_user(&state, &format!("tmpcc2-{}", unique_suffix())).await;
    let conn = state.pool.get().await.unwrap();
    let t1 = thread(&conn, user1, "Volume").await;
    let i1 = issue(&conn, t1, "1", 1).await;
    let t2 = thread(&conn, user2, "Volume").await;
    let i2 = issue(&conn, t2, "1", 1).await;

    // spawn two confirms
    let s1 = state.clone();
    let (tok1, c1, i1c) = (token1.clone(), csrf1.clone(), i1);
    let h1 = tokio::spawn(async move {
        send(&s1, call("POST", &format!("/api/v2/comicvine/issues/{i1c}/identity:confirm"), &tok1, &c1, Some(json!({"comicvine_issue_id": 1111})))).await
    });
    let s2 = state.clone();
    let (tok2, c2, i2c) = (token2.clone(), csrf2.clone(), i2);
    let h2 = tokio::spawn(async move {
        send(&s2, call("POST", &format!("/api/v2/comicvine/issues/{i2c}/identity:confirm"), &tok2, &c2, Some(json!({"comicvine_issue_id": 2222})))).await
    });
    let r1 = h1.await.unwrap();
    let r2 = h2.await.unwrap();
    println!("r1 status {:?}", r1.0);
    println!("r2 status {:?}", r2.0);
    let gcount: i64 = conn.query_one("SELECT count(*) FROM global_comicvine_issue_mappings", &[]).await.unwrap().get(0);
    println!("global count {}", gcount);
    let conflicts: i64 = conn.query_one("SELECT count(*) FROM global_comicvine_mapping_conflicts", &[]).await.unwrap().get(0);
    println!("conflicts {}", conflicts);
    // external id of global row
    let ext: String = conn.query_one("SELECT ei.external_id FROM global_comicvine_issue_mappings g JOIN external_identities ei ON ei.id=g.external_identity_id", &[]).await.unwrap().get(0);
    println!("global external_id {}", ext);
}
