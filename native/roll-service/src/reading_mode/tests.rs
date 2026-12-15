use super::*;
use axum::http::StatusCode;

fn test_map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn every_combination_maps_to_valid_mode() {
    // 3 brainpower x 4 pick = 12 combinations, mirroring Python all_answer_combinations.
    let brainpower = [
        ("easy", "light"),
        ("normal", "balanced"),
        ("substantial", "deep"),
    ];
    let picks = [
        ("momentum", "momentum"),
        ("familiar", "familiar"),
        ("explore", "explore"),
        ("random", "random"),
    ];
    let mut count = 0;
    for (brainpower_id, expected_bandwidth) in brainpower {
        for (pick_id, expected_intent) in picks {
            let (bandwidth, intent) = resolve_quiz_answers(&test_map(&[
                ("brainpower", brainpower_id),
                ("pick", pick_id),
            ]))
            .expect("valid combination");
            assert_eq!(bandwidth, expected_bandwidth);
            assert_eq!(intent, expected_intent);
            assert!(is_valid_reading_mode(&bandwidth, &intent));
            count += 1;
        }
    }
    assert_eq!(count, 12);
}

#[test]
fn combination_axes_are_independent() {
    for (brainpower, expected_bandwidth) in [
        ("easy", "light"),
        ("normal", "balanced"),
        ("substantial", "deep"),
    ] {
        for pick in ["momentum", "familiar", "explore", "random"] {
            let (bandwidth, _) =
                resolve_quiz_answers(&test_map(&[("brainpower", brainpower), ("pick", pick)]))
                    .expect("resolve");
            assert_eq!(bandwidth, expected_bandwidth);
        }
    }
    for (pick, expected_intent) in [
        ("momentum", "momentum"),
        ("familiar", "familiar"),
        ("explore", "explore"),
        ("random", "random"),
    ] {
        for brainpower in ["easy", "normal", "substantial"] {
            let (_, intent) =
                resolve_quiz_answers(&test_map(&[("brainpower", brainpower), ("pick", pick)]))
                    .expect("resolve");
            assert_eq!(intent, expected_intent);
        }
    }
}

#[test]
fn unknown_question_is_rejected() {
    let err = resolve_quiz_answers(&test_map(&[("not_a_question", "easy"), ("pick", "random")]))
        .expect_err("unknown question must fail");
    assert_eq!(err, "Unknown quiz question: 'not_a_question'");
}

#[test]
fn unknown_answer_is_rejected() {
    let err = resolve_quiz_answers(&test_map(&[("brainpower", "unknown"), ("pick", "random")]))
        .expect_err("unknown answer must fail");
    assert_eq!(err, "Unknown answer 'unknown' for question 'brainpower'");
}

#[test]
fn unknown_pick_answer_is_rejected() {
    let err = resolve_quiz_answers(&test_map(&[("brainpower", "easy"), ("pick", "nope")]))
        .expect_err("unknown pick answer must fail");
    assert_eq!(err, "Unknown answer 'nope' for question 'pick'");
}

#[test]
fn partial_answers_are_rejected() {
    let err = resolve_quiz_answers(&test_map(&[("brainpower", "easy")]))
        .expect_err("partial answers must fail");
    assert_eq!(
        err,
        "Quiz answers did not resolve both bandwidth and intent"
    );
}

#[test]
fn valid_mode_pairs() {
    assert!(is_valid_reading_mode("light", "momentum"));
    assert!(is_valid_reading_mode("balanced", "familiar"));
    assert!(is_valid_reading_mode("deep", "explore"));
    assert!(is_valid_reading_mode("deep", "random"));
    assert!(!is_valid_reading_mode("mystical", "momentum"));
    assert!(!is_valid_reading_mode("light", "unknown"));
    assert!(!is_valid_reading_mode("", ""));
}

#[test]
fn invalid_source_message_matches_python() {
    let source = "forced-onboarding";
    let error = unprocessable(format!("Invalid reading-mode source: '{source}'"));
    assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        error.detail(),
        "Invalid reading-mode source: 'forced-onboarding'"
    );
}

#[test]
fn invalid_values_message_matches_python() {
    let error = unprocessable(format!(
        "Invalid reading-mode values: '{}'/'{}'",
        "mystical", "momentum"
    ));
    assert_eq!(
        error.detail(),
        "Invalid reading-mode values: 'mystical'/'momentum'"
    );
}

#[test]
fn response_shape_has_nullable_mode_and_bool_flag() {
    // Wire contract: {bandwidth: null|str, intent, source, suggested: bool}
    let null_body = serde_json::json!({
        "bandwidth": null,
        "intent": null,
        "source": null,
        "suggested": true
    });
    let parsed: ReadingModeResponse =
        serde_json::from_value(null_body).expect("deserialize null mode");
    assert!(
        parsed.bandwidth.is_none()
            && parsed.intent.is_none()
            && parsed.source.is_none()
            && parsed.suggested
    );
    let set_body = serde_json::json!({
        "bandwidth": "deep",
        "intent": "explore",
        "source": "quiz",
        "suggested": false
    });
    let parsed: ReadingModeResponse =
        serde_json::from_value(set_body).expect("deserialize set mode");
    assert_eq!(parsed.bandwidth.as_deref(), Some("deep"));
    assert_eq!(parsed.intent.as_deref(), Some("explore"));
    assert_eq!(parsed.source.as_deref(), Some("quiz"));
    assert!(!parsed.suggested);
}

async fn db_state() -> (
    std::sync::Arc<AppState>,
    tokio_postgres::Client,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .expect("disposable Postgres");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
        .batch_execute("INSERT INTO users (id, username) VALUES (1, 'reader-1')")
        .await
        .expect("seed reader");
    (state, client, guard)
}

#[tokio::test]
async fn set_reading_mode_persists_manual_selection_through_handler() {
    let (state, client, _db) = db_state().await;
    let Json(body) = set_reading_mode(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Json(ReadingModeSetRequest {
            bandwidth: Some("deep".into()),
            intent: Some("explore".into()),
            answers: None,
            source: "manual".into(),
        }),
    )
    .await
    .expect("manual set must succeed");
    assert_eq!(body.bandwidth.as_deref(), Some("deep"));
    assert_eq!(body.intent.as_deref(), Some("explore"));
    assert_eq!(body.source.as_deref(), Some("manual"));
    assert!(!body.suggested);
    let row = client
        .query_one(
            "SELECT reading_bandwidth, reading_intent, reading_mode_source \
             FROM sessions WHERE user_id=1",
            &[],
        )
        .await
        .expect("persisted session");
    assert_eq!(row.get::<_, Option<String>>(0).as_deref(), Some("deep"));
    assert_eq!(row.get::<_, Option<String>>(1).as_deref(), Some("explore"));
    assert_eq!(row.get::<_, Option<String>>(2).as_deref(), Some("manual"));
}

#[tokio::test]
async fn suggest_then_dismiss_toggles_only_the_suggestion_flag() {
    let (state, client, _db) = db_state().await;
    let Json(suggested) =
        suggest_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
            .await
            .expect("suggest must succeed");
    assert!(suggested.suggested);
    let Json(dismissed) =
        dismiss_reading_mode_suggestion(State(state.clone()), AuthenticatedUser::for_test(1))
            .await
            .expect("dismiss must succeed");
    assert!(!dismissed.suggested);
    let row = client
        .query_one(
            "SELECT reading_mode_suggested FROM sessions WHERE user_id=1",
            &[],
        )
        .await
        .expect("persisted session");
    assert!(!row.get::<_, bool>(0));
}

#[tokio::test]
async fn get_reading_mode_without_a_session_creates_no_row() {
    let (state, client, _db) = db_state().await;
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("sessionless get must succeed");
    assert!(body.bandwidth.is_none() && body.intent.is_none() && body.source.is_none());
    assert!(!body.suggested);
    let count = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(count.get::<_, i32>(0), 0);
}

#[tokio::test]
async fn get_reading_mode_reads_the_live_session_without_creating_another() {
    let (state, client, _db) = db_state().await;
    client
        .batch_execute(
            "INSERT INTO sessions
                 (id, user_id, started_at, start_die, reading_bandwidth,
                  reading_intent, reading_mode_source, reading_mode_suggested)
             VALUES (1, 1, NOW(), 6, 'deep', 'explore', 'quiz', true)",
        )
        .await
        .expect("seed live session");
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("live get must succeed");
    assert_eq!(body.bandwidth.as_deref(), Some("deep"));
    assert_eq!(body.intent.as_deref(), Some("explore"));
    assert_eq!(body.source.as_deref(), Some("quiz"));
    assert!(body.suggested);
    let count = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(count.get::<_, i32>(0), 1);
}

#[tokio::test]
async fn dismiss_without_a_session_creates_no_row() {
    let (state, client, _db) = db_state().await;
    let Json(body) =
        dismiss_reading_mode_suggestion(State(state.clone()), AuthenticatedUser::for_test(1))
            .await
            .expect("sessionless dismiss must succeed");
    assert!(body.bandwidth.is_none() && body.intent.is_none() && body.source.is_none());
    assert!(!body.suggested);
    let count = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(count.get::<_, i32>(0), 0);
}
