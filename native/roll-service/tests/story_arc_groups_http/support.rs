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
    let (token, csrf, id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(state, &username).await;
    Reader { token, csrf, id }
}
