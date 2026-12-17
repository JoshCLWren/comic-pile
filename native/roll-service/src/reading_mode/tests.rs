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

pub(super) async fn db_state() -> (
    std::sync::Arc<AppState>,
    deadpool_postgres::Object,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let _admin = crate::test_support::required_test_admin_url();
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let client = crate::db::checkout(&state)
        .await
        .expect("disposable Postgres");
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
    // Sessionless (#4350): no sessions row; the transition is an event.
    let count = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(count.get::<_, i32>(0), 0);
    let event = client
        .query_one(
            "SELECT context->>'bandwidth', context->>'intent', \
                    context->>'source', session_id \
             FROM events WHERE type='reading_mode'",
            &[],
        )
        .await
        .expect("persisted mode event");
    assert_eq!(event.get::<_, Option<String>>(0).as_deref(), Some("deep"));
    assert_eq!(
        event.get::<_, Option<String>>(1).as_deref(),
        Some("explore")
    );
    assert_eq!(event.get::<_, Option<String>>(2).as_deref(), Some("manual"));
    assert_eq!(event.get::<_, Option<i32>>(3), None);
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
    // Sessionless (#4350): suggest/dismiss recorded events, created no row.
    let count = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(count.get::<_, i32>(0), 0);
    let events = client
        .query_one(
            "SELECT count(*)::int FROM events WHERE type='reading_mode'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(events.get::<_, i32>(0), 2);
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
async fn legacy_session_row_is_inert_without_a_mode_event() {
    // #3230: the session-scoped mode fallback was migrated onto
    // `reading_mode` event identity (U1797453837). The reader never
    // consults the row: without an event, GET reports the empty state and
    // writes nothing; the legacy row stays inert until #5886 drops it.
    let (state, client, _db) = db_state().await;
    client
        .batch_execute(
            "INSERT INTO sessions
                 (id, user_id, started_at, start_die, reading_bandwidth,
                  reading_intent, reading_mode_source, reading_mode_suggested)
             VALUES (1, 1, NOW(), 6, 'deep', 'explore', 'quiz', true)",
        )
        .await
        .expect("seed legacy session");
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("legacy get must succeed");
    assert!(body.bandwidth.is_none() && body.intent.is_none() && body.source.is_none());
    assert!(!body.suggested);
    let events = client
        .query_one(
            "SELECT count(*)::int FROM events WHERE type='reading_mode'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(events.get::<_, i32>(0), 0);
    let count = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(count.get::<_, i32>(0), 1);
}

#[tokio::test]
async fn put_then_get_roundtrips_sessionlessly_via_events() {
    let (state, client, _db) = db_state().await;
    let Json(set) = set_reading_mode(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Json(ReadingModeSetRequest {
            bandwidth: Some("balanced".into()),
            intent: Some("familiar".into()),
            answers: None,
            source: "manual".into(),
        }),
    )
    .await
    .expect("sessionless put must succeed");
    assert!(!set.suggested);
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("sessionless get must succeed");
    assert_eq!(body.bandwidth.as_deref(), Some("balanced"));
    assert_eq!(body.intent.as_deref(), Some("familiar"));
    assert_eq!(body.source.as_deref(), Some("manual"));
    let count = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(count.get::<_, i32>(0), 0);
}

#[tokio::test]
async fn suggest_after_put_preserves_mode_sessionlessly() {
    let (state, client, _db) = db_state().await;
    let _ = set_reading_mode(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Json(ReadingModeSetRequest {
            bandwidth: Some("deep".into()),
            intent: Some("random".into()),
            answers: None,
            source: "quiz".into(),
        }),
    )
    .await
    .expect("put must succeed");
    let Json(body) = suggest_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("suggest must succeed");
    assert_eq!(body.bandwidth.as_deref(), Some("deep"));
    assert_eq!(body.intent.as_deref(), Some("random"));
    assert!(body.suggested);
    let count = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(count.get::<_, i32>(0), 0);
}

#[tokio::test]
async fn newest_mode_event_wins_over_a_stale_legacy_row() {
    let (state, client, _db) = db_state().await;
    client
        .batch_execute(
            "INSERT INTO sessions
                 (id, user_id, started_at, start_die, reading_bandwidth,
                  reading_intent, reading_mode_source, reading_mode_suggested)
             VALUES (1, 1, NOW(), 6, 'deep', 'explore', 'manual', false)",
        )
        .await
        .expect("seed legacy session");
    let _ = set_reading_mode(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Json(ReadingModeSetRequest {
            bandwidth: Some("light".into()),
            intent: Some("momentum".into()),
            answers: None,
            source: "manual".into(),
        }),
    )
    .await
    .expect("bridged put must succeed");
    // A stale legacy-only write after the event must not resurrect.
    client
        .batch_execute("UPDATE sessions SET reading_bandwidth='deep' WHERE id=1")
        .await
        .unwrap();
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("get must succeed");
    assert_eq!(body.bandwidth.as_deref(), Some("light"));
    assert_eq!(body.intent.as_deref(), Some("momentum"));
}

#[tokio::test]
async fn repeated_noop_mode_transitions_write_no_further_events() {
    // #7097 repair: events are change-only. A dismissal/suggestion/PUT that
    // leaves the effective mode unchanged appends nothing.
    let (state, client, _db) = db_state().await;
    let user = AuthenticatedUser::for_test(1);
    async fn mode_events(client: &tokio_postgres::Client) -> i32 {
        client
            .query_one(
                "SELECT count(*)::int FROM events WHERE type='reading_mode'",
                &[],
            )
            .await
            .unwrap()
            .get::<_, i32>(0)
    }
    let _ = dismiss_reading_mode_suggestion(State(state.clone()), user)
        .await
        .expect("sessionless dismiss must succeed");
    assert_eq!(mode_events(&client).await, 0);
    let _ = suggest_reading_mode(State(state.clone()), user)
        .await
        .expect("suggest must succeed");
    assert_eq!(mode_events(&client).await, 1);
    let _ = suggest_reading_mode(State(state.clone()), user)
        .await
        .expect("repeated suggest must succeed");
    assert_eq!(mode_events(&client).await, 1);
    let _ = dismiss_reading_mode_suggestion(State(state.clone()), user)
        .await
        .expect("dismiss must succeed");
    assert_eq!(mode_events(&client).await, 2);
    let _ = dismiss_reading_mode_suggestion(State(state.clone()), user)
        .await
        .expect("repeated dismiss must succeed");
    assert_eq!(mode_events(&client).await, 2);
    let count = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(count.get::<_, i32>(0), 0);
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
