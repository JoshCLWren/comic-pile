//! Fixture setup for `roll_face_offer_http`, split out so the suite stays under its
//! file-size cap with its #7090-pattern register budget in place.

use super::*;

pub(super) async fn reader_with_series(count: i32) -> Reader {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-face-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("faces-{}", std::process::id());
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!(
                        "2001:db8::{:x}",
                        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
                    ),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": "correct-horse-battery"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .expect("csrf cookie")
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_owned();
    let client = state.pool.get().await.unwrap();
    let user_id: i32 = client
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    for position in 1..=count {
        let thread_id: i32 = client
            .query_one(
                "INSERT INTO threads
                    (user_id, title, issues_remaining, queue_position,
                     total_issues, reading_progress, status, is_blocked)
                 VALUES ($1, $2, 3, $3, 3, '0%', 'active', false)
                 RETURNING id",
                &[&user_id, &format!("Series {position}"), &position],
            )
            .await
            .unwrap()
            .get(0);
        let issue_id: i32 = client
            .query_one(
                "INSERT INTO issues (thread_id, position, status, issue_number, created_at)
                 VALUES ($1, 1, 'unread', '1', NOW()) RETURNING id",
                &[&thread_id],
            )
            .await
            .unwrap()
            .get(0);
        client
            .execute(
                "UPDATE threads SET next_unread_issue_id = $1 WHERE id = $2",
                &[&issue_id, &thread_id],
            )
            .await
            .unwrap();
    }
    drop(client);
    Reader {
        state,
        token,
        csrf,
        _guard: guard,
    }
}
