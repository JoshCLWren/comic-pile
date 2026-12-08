#![allow(clippy::unwrap_used, clippy::expect_used)]
use axum::{body::Body, http::{header, Request, StatusCode}, response::Response};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

async fn reg(state: Arc<AppState>) -> (String,String,i32) {
    let suffix = format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
    let username = format!("u{suffix}");
    let req = Request::builder().method("POST").uri("/api/v2/auth/register")
        .header(header::CONTENT_TYPE,"application/json")
        .body(Body::from(json!({"username":username,"email":format!("{username}@x.com"),"password":"correct-horse-battery"}).to_string())).unwrap();
    let res = router(state.clone()).oneshot(req).await.unwrap();
    let cookies: Vec<_> = res.headers().get_all(header::SET_COOKIE).iter().filter_map(|v|v.to_str().ok()).collect();
    let csrf = cookies.iter().find_map(|v| v.strip_prefix("csrf_token=")).map(|s| s.split(';').next().unwrap().to_string()).unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let v: Value = serde_json::from_slice(&body).unwrap();
    let token = v["access_token"].as_str().unwrap().to_string();
    // get user id via me
    let req = Request::builder().method("GET").uri("/api/v2/auth/me")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty()).unwrap();
    let res = router(state.clone()).oneshot(req).await.unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let v: Value = serde_json::from_slice(&body).unwrap();
    let uid = v["id"].as_i64().unwrap() as i32;
    (token, csrf, uid)
}

fn auth_req(method:&str, uri:&str, token:&str, csrf:&str, body: Option<Value>) -> Request<Body> {
    let mut b = Request::builder().method(method).uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={}", csrf));
    if body.is_some() { b = b.header(header::CONTENT_TYPE, "application/json"); }
    b.body(body.map(|v| Body::from(v.to_string())).unwrap_or(Body::empty())).unwrap()
}

#[tokio::test]
async fn smoke() {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(Config::from_lookup(|k| match k {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
        "RUST_ROLL_POOL_SIZE" => Some("2".into()),
        _ => None,
    }).unwrap()));
    let _g = test_support::reset_for_test(&state).await;
    let (token, csrf, uid) = reg(state.clone()).await;
    // seed issue
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!("INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,manual_creator_credits,is_test,is_blocked,queue_position_is_manual,created_at,total_issues) VALUES (1,{uid},'S',0,1,'active','[]',false,false,false,NOW(),1);
INSERT INTO issues (id,thread_id,issue_number,position,status,created_at) VALUES (10,1,'1',1,'unread',NOW());", )).await.unwrap();
    drop(conn);
    let (status, body) = {
        let req = auth_req("POST","/api/v2/reading-lists",&token,&csrf, Some(json!({"name":"L","mode":"loose","issue_ids":[10]})));
        let res = router(state.clone()).oneshot(req).await.unwrap();
        let s = res.status();
        let b = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (s, serde_json::from_slice::<Value>(&b).unwrap())
    };
    println!("CREATE {} {}", status, body);
    assert_eq!(status, StatusCode::CREATED);
    let list_id = body["id"].as_i64().unwrap();
    // check definition exists
    let conn = state.pool.get().await.unwrap();
    let cnt: i64 = conn.query_one("SELECT count(*) FROM global_cbl_definitions d JOIN global_cbl_definition_adoptions a ON a.definition_id=d.id WHERE a.custom_cbl_list_id=$1",&[&(list_id as i32)]).await.unwrap().get(0);
    println!("DEF COUNT {}", cnt);
    assert_eq!(cnt,1);
    // update
    let (status, body) = {
        let req = auth_req("PUT",&format!("/api/v2/reading-lists/{}",list_id),&token,&csrf, Some(json!({"name":"L2","mode":"loose","issue_ids":[10],"expected_updated_at": body["updated_at"]})));
        let res = router(state.clone()).oneshot(req).await.unwrap();
        let s = res.status();
        let b = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (s, serde_json::from_slice::<Value>(&b).unwrap_or(Value::Null))
    };
    println!("UPDATE {} {}", status, body);
    assert_eq!(status, StatusCode::OK);
    // delete
    let req = auth_req("DELETE",&format!("/api/v2/reading-lists/{}",list_id),&token,&csrf, None);
    let res = router(state.clone()).oneshot(req).await.unwrap();
    println!("DELETE {}", res.status());
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}
