use super::*;
use crate::reading_constraints::ThreadEligibility;
use axum::http::StatusCode;

#[test]
fn batch_bounds_match_the_canonical_python_request() {
    assert!(validate_thread_ids(&[1]).is_ok());
    // Literal bounds pin the contract value itself, not the constant.
    assert!(
        validate_thread_ids(&[1; 200]).is_ok(),
        "200 thread ids are accepted at the bound"
    );

    let empty = validate_thread_ids(&[]).expect_err("empty batch is rejected");
    assert_eq!(empty.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        empty.detail(),
        "thread_ids must contain between 1 and 200 entries"
    );

    let oversized = vec![1; 201];
    let rejected = validate_thread_ids(&oversized).expect_err("oversized batch is rejected");
    assert_eq!(rejected.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[test]
fn list_mode_projects_every_personal_mode_without_conflating_unordered() {
    for mode in ["strict", "loose", "unordered"] {
        assert_eq!(
            serde_json::to_value(list_mode_from_str(mode)).expect("mode serializes"),
            serde_json::json!(mode),
            "{mode} must project as itself"
        );
    }
    // Unknown legacy values keep the historical strict projection.
    assert_eq!(
        serde_json::to_value(list_mode_from_str("unknown")).expect("mode serializes"),
        serde_json::json!("strict")
    );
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
fn release_date_blocker_projects_publication_origin_exact_day_and_keeps_other_reasons() {
    fn empty_labels() -> BoundaryShadowLabels {
        BoundaryShadowLabels {
            threads: HashMap::new(),
            issues: HashMap::new(),
            lists: HashMap::new(),
            prerequisites: HashMap::new(),
            prerequisite_ids_by_thread: HashMap::new(),
        }
    }
    fn empty_snapshot() -> ReadingEligibilitySnapshot {
        ReadingEligibilitySnapshot {
            user_id: 1,
            threads: HashMap::new(),
            queued_thread_ids: HashSet::new(),
            excluded_issue_ids: HashSet::new(),
            unread_counts: HashMap::new(),
            issue_numbers: HashMap::new(),
            issue_labels: HashMap::new(),
            issue_thread_ids: HashMap::new(),
            list_labels: HashMap::new(),
            thread_labels: HashMap::new(),
            active_prerequisite_ids: HashSet::new(),
        }
    }
    fn gate(
        blocker: crate::reading_constraints::Blocker,
        described: Vec<i32>,
    ) -> crate::reading_blocker_projection::DescribedBlockerGate {
        crate::reading_blocker_projection::DescribedBlockerGate {
            blocker,
            described_issue_ids: described,
        }
    }

    let snapshot = empty_snapshot();
    let labels = empty_labels();

    // Typed release blocker: publication origin, exact day in the reason.
    let release = project_blocker(
        &snapshot,
        &labels,
        &gate(
            crate::reading_constraints::Blocker {
                kind: "release_date".to_string(),
                list_id: None,
                waiting_on_issue_ids: vec![],
                prerequisite_id: None,
                gate_issue_id: None,
                origin: None,
                provenance: vec![],
                release_date: Some("2026-12-16".to_string()),
            },
            vec![],
        ),
    );
    assert!(matches!(release.kind, BlockerKind::ReleaseDate));
    assert!(matches!(release.origin, BlockerOrigin::Publication));
    assert_eq!(release.reason, "Not released until 2026-12-16.");
    assert_eq!(release.release_date.as_deref(), Some("2026-12-16"));
    assert!(release.waiting_on.is_empty());
    assert!(release.editor.is_none());

    // A release gate without a stored day still degrades to a readable reason.
    let unknown = project_blocker(
        &snapshot,
        &labels,
        &gate(
            crate::reading_constraints::Blocker {
                kind: "release_date".to_string(),
                list_id: None,
                waiting_on_issue_ids: vec![],
                prerequisite_id: None,
                gate_issue_id: None,
                origin: None,
                provenance: vec![],
                release_date: None,
            },
            vec![],
        ),
    );
    assert_eq!(unknown.reason, "Not released yet.");
    assert!(unknown.release_date.is_none());

    // Other blocker explanations are untouched by the new kind.
    let prerequisite = project_blocker(
        &snapshot,
        &labels,
        &gate(
            crate::reading_constraints::Blocker {
                kind: "prerequisite".to_string(),
                list_id: None,
                waiting_on_issue_ids: vec![2],
                prerequisite_id: Some(9),
                gate_issue_id: None,
                origin: Some("reader".to_string()),
                provenance: vec!["reader".to_string()],
                release_date: None,
            },
            vec![2],
        ),
    );
    assert!(matches!(prerequisite.kind, BlockerKind::Prerequisite));
    assert!(matches!(
        prerequisite.origin,
        BlockerOrigin::ReaderPrerequisite
    ));
    assert_eq!(
        prerequisite.reason,
        "Reader prerequisite: read Issue 2 first"
    );
    assert!(prerequisite.release_date.is_none());

    let cycle = project_blocker(
        &snapshot,
        &labels,
        &gate(
            crate::reading_constraints::Blocker {
                kind: "reading_cycle".to_string(),
                list_id: None,
                waiting_on_issue_ids: vec![3, 4],
                prerequisite_id: None,
                gate_issue_id: None,
                origin: None,
                provenance: vec![],
                release_date: None,
            },
            vec![3, 4],
        ),
    );
    assert!(matches!(cycle.kind, BlockerKind::ReadingCycle));
    assert_eq!(
        cycle.reason,
        "Blocked by a dependency cycle involving Issue 3, Issue 4."
    );
    assert!(cycle.release_date.is_none());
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
