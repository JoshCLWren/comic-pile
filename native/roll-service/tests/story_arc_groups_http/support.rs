//! Fixture setup for `story_arc_groups_http`, split out so the suite stays under its
//! file-size cap with its #7090-pattern register budget in place.

use super::*;

pub(super) async fn send(
    state: &Arc<AppState>,
    request: Request<Body>,
) -> (StatusCode, Value, Vec<String>) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect::<Vec<_>>();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body, cookies)
}

fn cookie_value(cookies: &[String], name: &str) -> Option<String> {
    cookies.iter().find_map(|cookie| {
        cookie
            .strip_prefix(&format!("{name}="))
            .and_then(|rest| rest.split(';').next())
            .map(str::to_owned)
    })
}

pub(super) struct Reader {
    pub(super) token: String,
    pub(super) csrf: String,
    pub(super) id: i32,
}

pub(super) async fn register(state: &Arc<AppState>, label: &str) -> Reader {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let (status, body, cookies) = send(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", format!("198.51.100.{ip}"))
            .body(Body::from(
                json!({
                    "username": username,
                    "email": format!("{username}@example.com"),
                    "password": PASSWORD,
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let conn = state.pool.get().await.unwrap();
    let id = conn
        .query_one("SELECT id FROM users WHERE username=$1", &[&username])
        .await
        .unwrap()
        .get(0);
    Reader {
        token: body["access_token"].as_str().unwrap().to_owned(),
        csrf: cookie_value(&cookies, "csrf_token").expect("csrf cookie"),
        id,
    }
}
