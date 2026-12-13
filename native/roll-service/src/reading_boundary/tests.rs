use super::*;
use crate::reading_constraints::ThreadEligibility;
use axum::http::StatusCode;

#[test]
fn batch_bounds_match_the_canonical_python_request() {
    assert!(validate_thread_ids(&[1]).is_ok());
    assert!(validate_thread_ids(&[1; MAX_BATCH_THREAD_IDS]).is_ok());

    let empty = validate_thread_ids(&[]).expect_err("empty batch is rejected");
    assert_eq!(empty.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        empty.detail(),
        "thread_ids must contain between 1 and 200 entries"
    );

    let oversized = vec![1; MAX_BATCH_THREAD_IDS + 1];
    let rejected = validate_thread_ids(&oversized).expect_err("oversized batch is rejected");
    assert_eq!(rejected.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[test]
fn batch_response_exposes_the_deployment_evaluator() {
    for (evaluator, wire_value) in [
        (BoundaryEvaluator::Enabled, "enabled"),
        (BoundaryEvaluator::Unavailable, "unavailable"),
    ] {
        let response = ReadingBoundaryBatchResponseV2 {
            threads: HashMap::new(),
            evaluator,
        };
        let value =
            serde_json::to_value(response).expect("boundary batch response serializes to JSON");
        assert_eq!(value["threads"], serde_json::json!({}));
        assert_eq!(value["evaluator"], serde_json::json!(wire_value));
    }
}

#[test]
fn prerequisite_origin_label_mapping() {
    assert_eq!(
        prerequisite_origin_label(Some("reader")),
        "Reader prerequisite"
    );
    assert_eq!(
        prerequisite_origin_label(Some("converted")),
        "Converted prerequisite"
    );
    assert_eq!(prerequisite_origin_label(None), "Historical prerequisite");
    assert_eq!(
        prerequisite_origin_label(Some("unknown")),
        "Historical prerequisite"
    );
}

#[test]
fn summary_states_match_python() {
    let mut blockers = vec![];
    let next = Some(BoundaryIssue {
        issue_id: 1,
        thread_id: 1,
        thread_title: "Test".to_string(),
        issue_number: "1".to_string(),
        volume_label: None,
        label: "Test #1".to_string(),
        reading_lists: vec![],
    });

    assert_eq!(
        summary("Test", None, next.as_ref(), &blockers, 0),
        "Test is not currently active."
    );

    let state = ThreadEligibility {
        thread_id: 1,
        next_issue_id: None,
        eligible: false,
        blockers: vec![],
    };
    assert_eq!(
        summary("Test", Some(&state), None, &blockers, 0),
        "Test has no unread issues."
    );

    blockers.push(ReadingBoundaryBlocker {
        kind: BlockerKind::Prerequisite,
        origin: BlockerOrigin::ReaderPrerequisite,
        reason: "Reader prerequisite: read Fourth World #2 first".to_string(),
        waiting_on: vec![],
        editor: None,
            release_date: None,
    });
    assert_eq!(
        summary("Test", Some(&state), next.as_ref(), &blockers, 1),
        "Test #1 is waiting on 1 live requirement."
    );
}
