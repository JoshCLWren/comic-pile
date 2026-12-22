use super::*;
use crate::{db, test_support};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::json;

mod provenance_tests;

fn public_provenance() -> Value {
    json!({
        "classification": "public",
        "classification_reason": "Queue page behavior changed for every reader.",
        "user_visible_evidence": "frontend/src/pages/QueuePage.tsx now shows a saved-search filter.",
        "reader_reachable": true,
        "inspected_issue_numbers": [1070],
        "scope_fences": [],
        "contradicting_evidence": [],
        "reader_reachable_path": "Queue page at /queue",
    })
}

fn valid_payload(pr_number: i32, merge_sha: &str) -> ReleaseUpsertRequest {
    ReleaseUpsertRequest {
        source_repository: "JoshCLWren/comic-pile".to_string(),
        source_pr_number: Some(pr_number),
        source_merge_sha: Some(merge_sha.to_string()),
        merged_at: Some("2026-01-01T00:00:00Z".to_string()),
        released_at: "2026-01-01T00:00:00Z".to_string(),
        category: "What's New".to_string(),
        title: format!("Release {pr_number}"),
        summary: "A user-facing release summary".to_string(),
        body: Some("More release detail".to_string()),
        visibility: "public".to_string(),
        status: "published".to_string(),
        sort_order: 0,
        provenance_json: public_provenance(),
    }
}

async fn database_fixture() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

/// Serialize process-global writer-token access alongside the DB lock.
fn set_writer_token(token: Option<&str>) {
    match token {
        Some(value) => std::env::set_var("RELEASE_WRITER_TOKEN", value),
        None => std::env::remove_var("RELEASE_WRITER_TOKEN"),
    }
}

fn writer_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        "x-release-writer-token",
        "writer-secret".parse().expect("writer token header"),
    );
    headers
}

fn empty_headers() -> HeaderMap {
    HeaderMap::new()
}

#[test]
fn writer_token_requires_configuration_then_credential() {
    assert_eq!(
        check_writer_token(Some("writer-secret"), "")
            .unwrap_err()
            .status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        check_writer_token(None, "writer-secret")
            .unwrap_err()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        check_writer_token(Some("wrong"), "writer-secret")
            .unwrap_err()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert!(check_writer_token(Some("writer-secret"), "writer-secret").is_ok());
}

#[test]
fn escape_decoding_matches_python() {
    assert_eq!(
        decode_release_escapes(r"GitHub links added to What\u0027s New page"),
        "GitHub links added to What's New page"
    );
    assert_eq!(
        decode_release_escapes(r"The Roll page\'s rating view"),
        "The Roll page's rating view"
    );
}

#[test]
fn repair_matches_python_title_cases() {
    for (stored, expected) in [
        (
            ": add occasional ComicPile-noticed taste discovery card",
            "Add occasional ComicPile-noticed taste discovery card",
        ),
        (
            "Phase 2: capture the reader timezone on reading sessions",
            "Capture the reader timezone on reading sessions",
        ),
        ("Fix source_roll_event_id tracking", "Fix tracking"),
        (
            "Added `source_roll_event_id` instrumentation detail",
            "Added instrumentation detail",
        ),
        ("A new service in app/services/queue.py", "A new service"),
        ("...", ""),
    ] {
        let (title, _) = repair_release_copy(
            "JoshCLWren/comic-pile",
            Some(9101),
            stored,
            "A complete reader-facing summary for this release.",
        );
        assert_eq!(title, expected, "stored={stored}");
    }
}

#[test]
fn repair_summary_matches_python_cases() {
    assert_eq!(
        repair_summary(
            "of the recommendation-selection refactor introduces app/services/recommendation_selection.py, preserving exact candidate-pool boundaries",
            "Preserve exact legacy selection"
        ),
        ""
    );
    assert_eq!(
        repair_summary(
            "A new service in app/services/queue.py keeps your place. Reopening a comic resumes on the page you left.",
            "Queue keeps your place"
        ),
        "Reopening a comic resumes on the page you left."
    );
    assert_eq!(
        repair_summary(
            "Roll recovery now resumes interrupted sessions (#1886).",
            "Roll recovery now resumes interrupted sessions"
        ),
        ""
    );
    assert_eq!(
        repair_summary("The rollout reached phase 2.", "Rollout status"),
        ""
    );
    assert_eq!(
        repair_summary(
            "The API now supports importing a saved reading list.",
            "Improve imports"
        ),
        "The API now supports importing a saved reading list."
    );
    assert_eq!(
        repair_summary(
            "Refactor the repository layout and migrate the schema. Your saved filters now survive a reload.",
            "Saved filters survive reloads"
        ),
        "Your saved filters now survive a reload."
    );
}

#[test]
fn curated_repairs_match_python() {
    for (pr, stored, expected) in [
        (
            1881,
            "time on what\u{2019}s new",
            "Show relative and absolute timestamps on What's New",
        ),
        (
            1889,
            "errors when changing themes",
            "Theme changes now save your preference",
        ),
        (
            2394,
            "Commit reviewed material into a Reading Plan",
            "Add reviewed material to an existing Reading Plan",
        ),
        (
            2493,
            "Roling should not move the user to anywhere ont he screen",
            "Keep the Roll page at the cover art when reading boundaries load",
        ),
    ] {
        let (title, summary) = repair_release_copy(
            "JoshCLWren/comic-pile",
            Some(pr),
            stored,
            "Historical stored summary for this release.",
        );
        assert_eq!(title, expected);
        assert!(!summary.is_empty());
    }
}

#[test]
fn validation_mirrors_python_gates() {
    let mut payload = valid_payload(1201, &"a".repeat(40));
    assert!(validate_upsert_request(&payload).is_ok());

    payload.title = "T".to_string();
    let error = validate_upsert_request(&payload).unwrap_err();
    assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(error.detail().contains("title must contain meaningful"));

    payload = valid_payload(1213, &"7".repeat(40));
    payload.title = "incomplete #1551 fix for roll recovery".to_string();
    assert_eq!(
        validate_upsert_request(&payload).unwrap_err().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );

    payload = valid_payload(1220, &"5".repeat(40));
    payload.provenance_json = json!({"source": "github"});
    assert!(validate_upsert_request(&payload)
        .unwrap_err()
        .detail()
        .contains("provenance_json.classification"));
}

#[tokio::test]
async fn publish_upsert_reconcile_retract_round_trip() {
    let (state, _guard) = database_fixture().await;
    set_writer_token(Some("writer-secret"));
    let payload = valid_payload(1202, &"b".repeat(40));

    let Json(first) = publish(
        State(state.clone()),
        writer_headers(),
        Json(payload.clone()),
    )
    .await
    .expect("publish creates the ledger row");
    assert_eq!(first.source_pr_number, Some(1202));

    let mut updated_payload = payload.clone();
    updated_payload.summary = "Updated release summary".to_string();
    let Json(retry) = publish(
        State(state.clone()),
        writer_headers(),
        Json(updated_payload),
    )
    .await
    .expect("publish retries idempotently");
    assert_eq!(retry.id, first.id);
    assert_eq!(retry.summary, "Updated release summary");

    // Source reconciliation resolves the same identity without body.
    let Json(reconciled) = reconcile(
        State(state.clone()),
        writer_headers(),
        Query(SourceQuery {
            source_repository: Some("JoshCLWren/comic-pile".to_string()),
            source_pr_number: Some("1202".to_string()),
            source_merge_sha: None,
        }),
    )
    .await
    .expect("source reconciles");
    assert!(reconciled.exists);
    assert_eq!(reconciled.release.expect("release").id, first.id);

    // Public list/get serve the repaired projection.
    let Json(listed) = list(
        State(state.clone()),
        Query(ListQuery {
            limit: None,
            cursor: None,
        }),
    )
    .await
    .expect("list serves");
    assert!(listed.releases.iter().any(|item| item.id == first.id));

    let Json(fetched) = get(State(state.clone()), Path(first.id))
        .await
        .expect("get serves");
    assert_eq!(fetched.id, first.id);

    // Retraction removes it from the public ledger.
    let Json(retracted) = retract(State(state.clone()), writer_headers(), Path(first.id))
        .await
        .expect("retract succeeds");
    assert_eq!(retracted.status, "retracted");
    let fetched_after = get(State(state.clone()), Path(first.id)).await;
    assert_eq!(fetched_after.unwrap_err().status(), StatusCode::NOT_FOUND);

    let missing = retract(State(state.clone()), writer_headers(), Path(999999))
        .await
        .unwrap_err();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    set_writer_token(None);
}

#[tokio::test]
async fn publish_rejects_unauthorized_writers_and_conflicts() {
    let (state, _guard) = database_fixture().await;
    set_writer_token(Some("writer-secret"));
    let payload = valid_payload(1203, &"c".repeat(40));

    let rejected = publish(State(state.clone()), empty_headers(), Json(payload.clone()))
        .await
        .unwrap_err();
    assert_eq!(rejected.status(), StatusCode::UNAUTHORIZED);

    let Json(_) = publish(
        State(state.clone()),
        writer_headers(),
        Json(payload.clone()),
    )
    .await
    .expect("first publish");

    let conflicting = valid_payload(1204, &"c".repeat(40));
    let conflict_error = publish(State(state.clone()), writer_headers(), Json(conflicting))
        .await
        .unwrap_err();
    assert_eq!(conflict_error.status(), StatusCode::CONFLICT);

    set_writer_token(None);
}

#[tokio::test]
async fn public_read_hides_title_equals_summary_but_retract_still_works() {
    let (state, _guard) = database_fixture().await;
    set_writer_token(Some("writer-secret"));
    let mut payload = valid_payload(1303, &"c".repeat(40));
    payload.title = "makes issue and pull-request".to_string();
    payload.summary = "makes issue and pull-request".to_string();
    payload.category = "ROLL RECOVERY".to_string();

    let Json(created) = publish(State(state.clone()), writer_headers(), Json(payload))
        .await
        .expect("hidden row publishes");
    let fetched = get(State(state.clone()), Path(created.id)).await;
    assert_eq!(fetched.unwrap_err().status(), StatusCode::NOT_FOUND);

    let Json(retracted) = retract(State(state.clone()), writer_headers(), Path(created.id))
        .await
        .expect("hidden row retracts");
    assert_eq!(retracted.status, "retracted");

    set_writer_token(None);
}

#[tokio::test]
async fn public_list_repairs_historical_copy_without_mutating_rows() {
    let (state, _guard) = database_fixture().await;
    let connection = db::checkout(&state).await.expect("fixture connection");
    connection
        .batch_execute(
            "INSERT INTO releases (source_repository, source_pr_number, released_at, category, title, summary, visibility, status, sort_order, provenance_json, created_at, updated_at) VALUES ('JoshCLWren/comic-pile', 9201, NOW(), 'What''s New', ': add occasional ComicPile-noticed taste discovery card', 'A new service in app/services/queue.py keeps your place.', 'public', 'published', 0, '{}'::json, NOW(), NOW())",
        )
        .await
        .expect("seed repair fixture");
    drop(connection);

    let Json(listed) = list(
        State(state.clone()),
        Query(ListQuery {
            limit: Some("100".to_string()),
            cursor: None,
        }),
    )
    .await
    .expect("list repairs");
    let item = listed
        .releases
        .iter()
        .find(|item| item.title == "Add occasional ComicPile-noticed taste discovery card")
        .expect("repaired title is served");
    assert!(!item.summary.contains("app/services"));

    set_writer_token(None);
}

#[test]
fn release_cursor_round_trips_and_rejects_tampering() {
    let cursor = ReleaseCursor {
        released_at: "2026-01-01 00:00:00+00".to_string(),
        sort_order: 2,
        id: 7,
    };
    assert_eq!(
        decode_release_cursor(&encode_release_cursor(&cursor).expect("encode"))
            .expect("round trip"),
        cursor
    );
    let bad = [
        "not-base64".to_string(),
        String::new(),
        URL_SAFE_NO_PAD.encode("{}"),
        URL_SAFE_NO_PAD.encode(r#"{"released_at":"","sort_order":0,"id":1}"#),
        URL_SAFE_NO_PAD.encode(r#"{"released_at":"2026-01-01 00:00:00+00","sort_order":0,"id":0}"#),
        format!("{}!", encode_release_cursor(&cursor).expect("encode")),
    ];
    for token in bad {
        assert_eq!(
            decode_release_cursor(&token).unwrap_err().status(),
            StatusCode::BAD_REQUEST,
            "{token}"
        );
    }
}

#[tokio::test]
async fn public_list_walks_keyset_pages_across_ties_without_duplicates_or_gaps() {
    let (state, _guard) = database_fixture().await;
    let connection = db::checkout(&state).await.expect("fixture connection");
    // Ties on released_at and on (released_at, sort_order) force the id
    // tie-break across page boundaries.
    for (index, (released_at, sort_order, title)) in [
        (
            "2026-01-01T00:00:00Z",
            0,
            "same instant, same order, first id",
        ),
        (
            "2026-01-01T00:00:00Z",
            0,
            "same instant, same order, second id",
        ),
        (
            "2026-01-01T00:00:00Z",
            0,
            "same instant, same order, third id",
        ),
        ("2026-01-01T00:00:00Z", 1, "same instant, higher order"),
        ("2025-12-31T23:59:59Z", 5, "older instant"),
    ]
    .into_iter()
    .enumerate()
    {
        connection
            .execute(
                "INSERT INTO releases (source_repository, source_pr_number, released_at, category, title, summary, visibility, status, sort_order, provenance_json, created_at, updated_at) VALUES ('JoshCLWren/comic-pile', $1, $2::text::timestamptz, 'What''s New', $3, 'A reader-facing summary', 'public', 'published', $4, '{}'::json, NOW(), NOW())",
                &[&(9300 + index as i32), &released_at, &title, &sort_order],
            )
            .await
            .expect("seed release");
    }
    let expected: Vec<i32> = connection
        .query(
            "SELECT id FROM releases WHERE status = 'published' AND visibility = 'public' AND title <> summary ORDER BY released_at DESC, sort_order DESC, id DESC",
            &[],
        )
        .await
        .expect("expected order")
        .iter()
        .map(|row| row.get(0))
        .collect();
    drop(connection);
    assert_eq!(expected.len(), 5);

    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..10 {
        let Json(page) = list(
            State(state.clone()),
            Query(ListQuery {
                limit: Some("2".to_string()),
                cursor: cursor.clone(),
            }),
        )
        .await
        .expect("keyset page");
        assert!(page.releases.len() <= 2);
        seen.extend(page.releases.iter().map(|release| release.id));
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(seen, expected, "every row exactly once, in order");
}
