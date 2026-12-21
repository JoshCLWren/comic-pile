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
    let (token, csrf, user_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;
    let client = state.pool.get().await.unwrap();
    // This suite covers the Deep Cut face, so the reader turns special faces
    // on (#7528). They are off by default.
    client
        .execute(
            "INSERT INTO user_preferences (user_id, special_faces_enabled, created_at, updated_at)
             VALUES ($1, true, NOW(), NOW())",
            &[&user_id],
        )
        .await
        .unwrap();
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
