//! #3230 durable reading-mode state: the session-scoped fallback was
//! migrated onto `reading_mode` event identity (U1797453837) and the reader
//! is event-sourced. These tests pin the migration parity (the event carries
//! the row's exact values), the explicit persistence policy (migrated state
//! outlives the inert session row), the explicit SQL NULL `events.context`
//! handling, and the change-only event write path under concurrency.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::tests::db_state;
use super::*;

const LEGACY_MODE_ROW: &str = "INSERT INTO sessions
     (id, user_id, started_at, start_die, reading_bandwidth,
      reading_intent, reading_mode_source, reading_mode_suggested)
 VALUES (1, 1, NOW(), 6, 'deep', 'explore', 'quiz', true)";

/// Insert a `reading_mode` event in exactly the shape U1797453837 produces
/// from the legacy row (`json_build_object` over the row columns), so the
/// parity assertions exercise the real migration output shape.
async fn seed_backfilled_mode_event(client: &tokio_postgres::Client) {
    client
        .batch_execute(
            "INSERT INTO events (type, user_id, context, timestamp)
             SELECT 'reading_mode', s.user_id,
                    json_build_object('bandwidth', s.reading_bandwidth,
                                      'intent', s.reading_intent,
                                      'source', s.reading_mode_source,
                                      'suggested', s.reading_mode_suggested)::text,
                    NOW()
             FROM sessions s WHERE s.id = 1",
        )
        .await
        .expect("seed backfill-shaped event");
}

async fn mode_event_count(client: &tokio_postgres::Client) -> i32 {
    client
        .query_one(
            "SELECT count(*)::int FROM events WHERE type='reading_mode'",
            &[],
        )
        .await
        .expect("mode event count")
        .get::<_, i32>(0)
}

async fn put_mode(
    state: std::sync::Arc<AppState>,
    bandwidth: &str,
    intent: &str,
) -> Result<Json<ReadingModeResponse>, crate::ApiError> {
    set_reading_mode(
        State(state),
        AuthenticatedUser::for_test(1),
        Json(ReadingModeSetRequest {
            bandwidth: Some(bandwidth.to_string()),
            intent: Some(intent.to_string()),
            answers: None,
            source: "manual".to_string(),
        }),
    )
    .await
}

#[tokio::test]
async fn migrated_mode_state_is_served_from_the_event_after_the_row_is_gone() {
    let (state, client, _db) = db_state().await;
    client
        .batch_execute(LEGACY_MODE_ROW)
        .await
        .expect("seed legacy row");
    seed_backfilled_mode_event(&client).await;
    // Parity: the migrated event carries the row's exact values, so the
    // event-sourced reader serves exactly what the legacy fallback served.
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("migrated get must succeed");
    assert_eq!(body.bandwidth.as_deref(), Some("deep"));
    assert_eq!(body.intent.as_deref(), Some("explore"));
    assert_eq!(body.source.as_deref(), Some("quiz"));
    assert!(body.suggested);
    // Persistence policy (owner directive 2026-12-16): converting the
    // session-scoped fallback to durable state intentionally outlives the
    // session window — the state survives removal of the inert row and is
    // superseded only by a newer mode event.
    client
        .batch_execute("DELETE FROM sessions")
        .await
        .expect("remove inert row");
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("get after row removal");
    assert_eq!(body.bandwidth.as_deref(), Some("deep"));
    assert_eq!(body.intent.as_deref(), Some("explore"));
    assert_eq!(body.source.as_deref(), Some("quiz"));
    assert!(body.suggested);
    let count = client
        .query_one("SELECT count(*)::int FROM sessions", &[])
        .await
        .unwrap();
    assert_eq!(count.get::<_, i32>(0), 0);
}

#[tokio::test]
async fn a_newer_event_supersedes_backfilled_legacy_state() {
    let (state, client, _db) = db_state().await;
    client
        .batch_execute(LEGACY_MODE_ROW)
        .await
        .expect("seed legacy row");
    seed_backfilled_mode_event(&client).await;
    let Json(set) = put_mode(state.clone(), "light", "momentum")
        .await
        .expect("put after migration");
    assert_eq!(set.bandwidth.as_deref(), Some("light"));
    assert_eq!(set.intent.as_deref(), Some("momentum"));
    assert!(!set.suggested);
    // The newer transition wins; the migrated state is never resurrected
    // over it, and the inert row cannot shadow the event either.
    client
        .batch_execute("UPDATE sessions SET reading_bandwidth='deep' WHERE id=1")
        .await
        .unwrap();
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("get must succeed");
    assert_eq!(body.bandwidth.as_deref(), Some("light"));
    assert_eq!(body.intent.as_deref(), Some("momentum"));
    assert_eq!(mode_event_count(&client).await, 2);
}

#[tokio::test]
async fn sql_null_mode_context_is_handled_explicitly() {
    let (state, client, _db) = db_state().await;
    // A state-carrying event first, so the NULL-context event is newest.
    client
        .batch_execute(
            "INSERT INTO events (type, user_id, context, timestamp)
             VALUES ('reading_mode', 1,
                     '{\"bandwidth\": \"light\", \"intent\": \"momentum\",
                       \"source\": \"manual\", \"suggested\": false}'::json,
                     NOW() - interval '1 hour')",
        )
        .await
        .expect("seed state event");
    // SQL NULL context: no context recorded. Distinct from a JSON `null`
    // context; both carry no mode fields, and neither may panic the reader.
    client
        .batch_execute(
            "INSERT INTO events (type, user_id, context, timestamp)
             VALUES ('reading_mode', 1, NULL, NOW())",
        )
        .await
        .expect("seed NULL-context event");
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("SQL NULL context get must succeed");
    assert!(body.bandwidth.is_none() && body.intent.is_none() && body.source.is_none());
    assert!(!body.suggested);
    // A JSON `null` context is the other explicit branch: present-but-null,
    // also no mode fields, also no panic.
    client
        .batch_execute(
            "INSERT INTO events (type, user_id, context, timestamp)
             VALUES ('reading_mode', 1, 'null'::json, NOW())",
        )
        .await
        .expect("seed JSON-null-context event");
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("JSON null context get must succeed");
    assert!(body.bandwidth.is_none() && body.intent.is_none() && body.source.is_none());
    assert!(!body.suggested);
}

#[tokio::test]
async fn mode_write_after_migration_appends_exactly_one_change_event() {
    // Change-only semantics against migrated state: the backfill already
    // carries suggested=true, so a suggestion is a no-op; a dismissal writes
    // exactly one event and never touches the inert legacy row.
    let (state, client, _db) = db_state().await;
    client
        .batch_execute(LEGACY_MODE_ROW)
        .await
        .expect("seed legacy row");
    seed_backfilled_mode_event(&client).await;
    let Json(suggested) =
        suggest_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
            .await
            .expect("suggest must succeed");
    assert!(suggested.suggested);
    assert_eq!(mode_event_count(&client).await, 1);
    let Json(dismissed) =
        dismiss_reading_mode_suggestion(State(state.clone()), AuthenticatedUser::for_test(1))
            .await
            .expect("dismiss must succeed");
    assert!(!dismissed.suggested);
    assert_eq!(mode_event_count(&client).await, 2);
    let row = client
        .query_one(
            "SELECT reading_bandwidth, reading_intent, reading_mode_source,
                    reading_mode_suggested
             FROM sessions WHERE id = 1",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, Option<String>>(0).as_deref(), Some("deep"));
    assert_eq!(row.get::<_, Option<String>>(1).as_deref(), Some("explore"));
    assert_eq!(row.get::<_, Option<String>>(2).as_deref(), Some("quiz"));
    assert!(row.get::<_, bool>(3));
}

#[tokio::test]
async fn concurrent_identical_writes_accumulate_exactly_one_event() {
    // The writers hold the queue+session advisory locks, so concurrent
    // identical transitions serialize: the second sees the first's committed
    // state and appends nothing (the change-only invariant holds under
    // concurrency instead of duplicating a no-op event).
    let (state, client, _db) = db_state().await;
    let (first, second) = tokio::join!(
        put_mode(state.clone(), "light", "momentum"),
        put_mode(state.clone(), "light", "momentum")
    );
    first.expect("first concurrent put");
    second.expect("second concurrent put");
    assert_eq!(mode_event_count(&client).await, 1);
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("get must succeed");
    assert_eq!(body.bandwidth.as_deref(), Some("light"));
    assert_eq!(body.intent.as_deref(), Some("momentum"));
}

#[tokio::test]
async fn concurrent_distinct_writes_record_both_transitions() {
    // Two different concurrent transitions each append their own event; the
    // effective state is exactly one of the two complete transitions.
    let (state, client, _db) = db_state().await;
    let (first, second) = tokio::join!(
        put_mode(state.clone(), "light", "momentum"),
        put_mode(state.clone(), "deep", "explore")
    );
    first.expect("first concurrent put");
    second.expect("second concurrent put");
    assert_eq!(mode_event_count(&client).await, 2);
    let Json(body) = get_reading_mode(State(state.clone()), AuthenticatedUser::for_test(1))
        .await
        .expect("get must succeed");
    let effective = (
        body.bandwidth.as_deref().unwrap_or(""),
        body.intent.as_deref().unwrap_or(""),
    );
    assert!(
        matches!(effective, ("light", "momentum") | ("deep", "explore")),
        "effective state must be one complete transition, got {effective:?}"
    );
}
