use super::*;
use crate::{
    option_inputs::{
        OverlapDecision, Prerequisite, ReadingEntry, ReadingList, UnresolvedReference,
    },
    reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility},
    test_support,
};

fn inputs() -> OptionInputs {
    OptionInputs {
        core: CoreReadingInputs {
            threads: vec![ReadingThread {
                id: 8,
                status: "active".into(),
                title: "B.P.R.D.".into(),
            }],
            issues: vec![
                ReadingIssue {
                    id: 11,
                    thread_id: 8,
                    position: 1,
                    status: "unread".into(),
                    issue_number: "130".into(),
                    on_sale_date: None,
                },
                ReadingIssue {
                    id: 14,
                    thread_id: 8,
                    position: 2,
                    status: "unread".into(),
                    issue_number: "142".into(),
                    on_sale_date: None,
                },
            ],
            stored: vec![StoredThreadEligibility {
                thread_id: 8,
                next_issue_id: None,
                is_blocked: false,
                queue_position: 1,
            }],
        },
        thread_volumes: BTreeMap::new(),
        lists: vec![ReadingList {
            list_id: 7,
            mode: "strict".into(),
            name: "Julix".into(),
            entries: vec![
                ReadingEntry {
                    issue_id: 14,
                    gate: "none".into(),
                    skipped: false,
                },
                ReadingEntry {
                    issue_id: 11,
                    gate: "none".into(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![] as Vec<OverlapDecision>,
        }],
        prerequisites: vec![Prerequisite {
            prerequisite_id: 5,
            source_issue_id: 11,
            target_issue_id: 14,
            origin: "reader".into(),
            provenance: vec![],
        }],
        excluded_issue_ids: BTreeSet::new(),
        unresolved: vec![],
        roll_tag_filter: None,
        roll_filter_issue_tag_hits: std::collections::BTreeMap::new(),
        as_of_date: None,
    }
}

#[test]
fn projection_names_edges_lists_and_safe_repairs() {
    let source = inputs();
    let validated = crate::reading_constraints::ValidatedReadingInputs::contained(
        source.clone(),
        &BTreeMap::from([(7, "Julix".to_string())]),
    )
    .unwrap();
    let graph = project(&source, &validated, None);
    assert_eq!(graph.status, ReadingGraphStatus::Cycle);
    assert!(!graph.cycles.is_empty());
    assert_eq!(graph.cycles[0].edges[0].source.series_title, "B.P.R.D.");
    assert_eq!(graph.affected_lists[0].name, "Julix");
    assert!(graph
        .repairs
        .iter()
        .any(|repair| repair.action == "delete_list" && repair.list_id == Some(7)));
    assert!(graph
        .repairs
        .iter()
        .any(|repair| repair.action == "delete_list_entry" && repair.issue_id == Some(11)));
    assert!(graph
        .repairs
        .iter()
        .any(|repair| repair.action == "delete_prerequisite" && repair.prerequisite_id == Some(5)));
    // Repair previews project an in-memory state, not stored legacy rows.
    assert!(graph.frontier_audit.is_none());
}

#[test]
fn status_parity_covers_healthy_cyclic_and_invalid_snapshots() {
    let names = BTreeMap::from([(7, "Julix".to_string())]);

    // Healthy: one strict entry and no reader prerequisite.
    let mut healthy = inputs();
    healthy.lists[0].entries = vec![ReadingEntry {
        issue_id: 11,
        gate: "none".into(),
        skipped: false,
    }];
    healthy.prerequisites = vec![];
    let validated =
        crate::reading_constraints::ValidatedReadingInputs::contained(healthy.clone(), &names)
            .unwrap();
    assert_eq!(
        ReadingGraphStatus::of(&healthy, Some(&validated)),
        ReadingGraphStatus::Ok
    );
    assert_eq!(
        project(&healthy, &validated, None).status,
        ReadingGraphStatus::Ok
    );
    // Without a validation result health cannot be proven; a missing status
    // must never masquerade as a healthy graph.
    assert_eq!(
        ReadingGraphStatus::of(&healthy, None),
        ReadingGraphStatus::Invalid
    );

    // Cycle: the fixture's list order and reader prerequisite disagree.
    let cyclic = inputs();
    let validated =
        crate::reading_constraints::ValidatedReadingInputs::contained(cyclic.clone(), &names)
            .unwrap();
    assert_eq!(
        ReadingGraphStatus::of(&cyclic, Some(&validated)),
        ReadingGraphStatus::Cycle
    );
    assert_eq!(
        project(&cyclic, &validated, None).status,
        ReadingGraphStatus::Cycle
    );

    // Invalid: an unresolved reference is never healthy, even though the
    // remaining raw rows still look acyclic.
    let mut invalid = healthy;
    invalid.unresolved.push(UnresolvedReference {
        kind: "list_entry",
        object_id: 999,
    });
    assert_eq!(
        ReadingGraphStatus::of(&invalid, None),
        ReadingGraphStatus::Invalid
    );
    assert_eq!(
        invalid_response(&invalid).status,
        ReadingGraphStatus::Invalid
    );
}

#[test]
fn reading_graph_response_carries_the_frontier_audit() {
    use crate::option_inputs::LegacyDependencyRow;
    // Acyclic fixture: the strict list holds only the frontier, so Reading List
    // offers issue 11 today while the inert legacy edge from unread issue
    // 14 still records possible reader intent.
    let source = {
        let mut source = inputs();
        source.lists[0].mode = "strict".into();
        source.lists[0].entries = vec![ReadingEntry {
            issue_id: 11,
            gate: "none".into(),
            skipped: false,
        }];
        source.prerequisites = vec![];
        source
    };
    let validated = crate::reading_constraints::ValidatedReadingInputs::contained(
        source.clone(),
        &BTreeMap::from([(7, "Julix".to_string())]),
    )
    .unwrap();
    let legacy = vec![LegacyDependencyRow {
        id: 5001,
        source_issue_id: 14,
        target_issue_id: 11,
        origin: None,
        classification: None,
        provenance: None,
        note: None,
        source_owned: true,
    }];
    let graph = project(
        &source,
        &validated,
        Some(&crate::option_inputs::LegacyDependencyEvidence::from_rows(
            legacy,
        )),
    );
    let audit = graph.frontier_audit.expect("audit present");
    assert_eq!(audit.frontiers_examined, 1);
    assert_eq!(audit.findings.len(), 1);
    assert_eq!(audit.findings[0].frontier_issue_id, 11);
    assert_eq!(audit.findings[0].list_memberships[0].list_id, 7);
    assert_eq!(audit.findings[0].legacy_evidence[0].dependency_id, 5001);
    assert_eq!(
        audit.findings[0].legacy_evidence[0].evidence_class,
        "legacy_canonical_unclassified"
    );
}

#[test]
fn repair_simulation_restores_an_acyclic_graph() {
    let mut source = inputs();
    let removed = remove_from_inputs(
        &mut source,
        &ReadingGraphRepairAction::DeleteList { list_id: 7 },
    )
    .unwrap();
    assert_eq!(removed, "Reading List deleted");
    let validated =
        crate::reading_constraints::ValidatedReadingInputs::contained(source, &BTreeMap::new())
            .unwrap();
    assert!(validated.graph_problem().is_none());
}

#[test]
fn cycle_conflict_emits_structured_422_with_edge_path() {
    let inputs = inputs();
    let edge = crate::reading_constraints::ConstraintEdge {
        source_issue_id: 11,
        target_issue_id: 14,
        origin: "list order".to_string(),
        prerequisite_origin: None,
        provenance: vec!["Julix".to_string()],
        list_id: Some(7),
    };
    let error = custom_cbl_cycle_conflict(
        crate::reading_constraints::ValidationError::Cycle {
            message: "cycle".to_string(),
            edges: vec![edge],
        },
        &inputs,
    );
    assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let detail = error.structured_detail().expect("structured cycle detail");
    assert_eq!(detail["code"], "reading_list_cycle");
    let path = detail["path"].as_array().expect("cycle edge path");
    assert_eq!(path.len(), 1);
    assert_eq!(path[0]["source_issue_id"], 11);
    assert_eq!(path[0]["source_thread_id"], 8);
    assert_eq!(path[0]["source_issue_name"], "B.P.R.D. #130");
    assert_eq!(path[0]["target_issue_name"], "B.P.R.D. #142");
    assert_eq!(path[0]["origin"], "list order");
    assert_eq!(path[0]["provenance"], serde_json::json!(["Julix"]));
}

/// Seed the issue #4198 fixture chain for reader 9101 and an unrelated
/// library for reader 9102. The legacy canonical edge (Dependency 1860
/// shape: `origin=NULL`) points from unread X-Men #1/2 into the UXM #361
/// frontier; a converted row with classification C adds class coverage.
async fn frontier_audit_fixture(state: &Arc<AppState>) {
    let connection = db::checkout(state).await.expect("fixture connection");
    connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9101, 'frontier-audit-a'), (9102, 'frontier-audit-b');
                 INSERT INTO threads (id, user_id, title, issues_remaining, queue_position,
                                      status, total_issues)
                 VALUES (9305, 9101, 'Uncanny X-Men', 1, 1, 'active', 2),
                        (9306, 9101, 'X-Men', 2, 2, 'active', 2),
                        (9401, 9102, 'Unrelated Series', 1, 1, 'active', 2);
                 INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
                     (9028, 9305, '360', 'read', NOW(), 1),
                     (9029, 9305, '361', 'unread', NOW(), 2),
                     (9201, 9306, '80', 'unread', NOW(), 1),
                     (9202, 9306, '1/2', 'unread', NOW(), 2),
                     (9402, 9401, '1', 'read', NOW(), 1),
                     (9403, 9401, '2', 'unread', NOW(), 2);
                 UPDATE threads SET next_unread_issue_id = 9029 WHERE id = 9305;
                 UPDATE threads SET next_unread_issue_id = 9201 WHERE id = 9306;
                 UPDATE threads SET next_unread_issue_id = 9403 WHERE id = 9401;
                 INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
                 VALUES (9701, 9101, '90s crossovers', 'loose', NOW(), NOW());
                 INSERT INTO custom_cbl_entries (id, list_id, issue_id, position, created_at, gate, skipped)
                 VALUES (9801, 9701, 9029, 1, NOW(), 'none', false);
                 INSERT INTO dependencies (id, source_issue_id, target_issue_id, origin, created_at)
                 VALUES (9901, 9202, 9029, NULL, NOW());
                 INSERT INTO dependencies (id, source_issue_id, target_issue_id, origin,
                                           classification, provenance, created_at)
                 VALUES (9902, 9201, 9029, 'converted', 'C', 'generation evidence', NOW());
                 INSERT INTO dependencies (id, source_issue_id, target_issue_id, origin, created_at)
                 VALUES (9903, 9402, 9403, NULL, NOW());",
            )
            .await
            .expect("seed frontier audit fixture");
    drop(connection);
}

async fn dependency_count(state: &Arc<AppState>) -> i64 {
    let connection = db::checkout(state).await.expect("count connection");
    connection
        .query_one("SELECT COUNT(*) FROM dependencies", &[])
        .await
        .expect("dependency count")
        .get(0)
}

#[tokio::test]
async fn reading_graph_treats_unknown_historical_prerequisite_as_enforced_to_disposable_postgres() {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    frontier_audit_fixture(&state).await;
    let before = dependency_count(&state).await;

    let response = reading_graph(
        State(state.clone()),
        AuthenticatedUser::for_test(9101),
        HeaderMap::new(),
    )
    .await
    .expect("reading graph for reader A");
    let response: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 1_000_000)
            .await
            .expect("reading graph body"),
    )
    .expect("reading graph JSON");
    assert_eq!(response["status"], "ok");
    let audit = &response["frontier_audit"];
    assert!(!audit.is_null(), "audit present");
    assert_eq!(audit["frontiers_examined"], 2);
    // dep 9901 is origin NULL (unknown historical): it stays enforced
    // without fabricated reader origin, so it protects UXM #361.
    assert_eq!(audit["frontiers_protected"], 1);
    assert_eq!(audit["unprotected_frontiers"], 0);
    assert!(audit["findings"].as_array().is_some_and(Vec::is_empty));
    assert_eq!(audit["actionable_reader_prerequisites"], 1);
    // dep 9902 is converted: still inert audit evidence.
    assert_eq!(audit["inert_evidence_rows"], 1);
    assert_eq!(
        audit["inert_evidence_counts"]["converted_classification_c"],
        1
    );

    // An independent reader's library is untouched: their own NULL-origin
    // edge is enforced for that reader. The source is read, so the frontier
    // is eligible (not protected by an unsatisfied constraint, not a gap).
    let other = reading_graph(
        State(state.clone()),
        AuthenticatedUser::for_test(9102),
        HeaderMap::new(),
    )
    .await
    .expect("reading graph for reader B");
    let other: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(other.into_body(), 1_000_000)
            .await
            .expect("reading graph body"),
    )
    .expect("reading graph JSON");
    assert_eq!(other["status"], "ok");
    let other_audit = &other["frontier_audit"];
    assert!(!other_audit.is_null(), "audit present");
    assert_eq!(other_audit["frontiers_examined"], 1);
    assert_eq!(other_audit["frontiers_protected"], 0);
    assert_eq!(other_audit["unprotected_frontiers"], 0);
    assert_eq!(other_audit["actionable_reader_prerequisites"], 1);
    assert_eq!(other_audit["inert_evidence_rows"], 0);
    assert!(other_audit["findings"].as_array().is_some_and(Vec::is_empty));

    // Read-only: the handler must not mutate a single row.
    assert_eq!(dependency_count(&state).await, before);
}

#[tokio::test]
async fn authored_prerequisite_removes_frontier_finding_to_disposable_postgres() {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    frontier_audit_fixture(&state).await;

    // Author the correction explicitly: the owner-approved repair promotes
    // exactly the one legacy edge to a reviewed reader-authored
    // prerequisite — never a bulk reclassification of legacy rows.
    let connection = db::checkout(&state).await.expect("author connection");
    connection
        .batch_execute(
            "UPDATE dependencies SET origin = 'reader', classification = 'A',
                        provenance = 'Reader-authored through the Dependency Builder'
                 WHERE id = 9901;",
        )
        .await
        .expect("seed authored prerequisite");
    drop(connection);

    let response = reading_graph(
        State(state.clone()),
        AuthenticatedUser::for_test(9101),
        HeaderMap::new(),
    )
    .await
    .expect("reading graph after authoring");
    let response: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 1_000_000)
            .await
            .expect("reading graph body"),
    )
    .expect("reading graph JSON");
    let audit = &response["frontier_audit"];
    assert!(
        audit["findings"].as_array().is_some_and(Vec::is_empty),
        "the explicitly authored prerequisite protects the frontier"
    );
    assert_eq!(audit["actionable_reader_prerequisites"], 1);
    assert_eq!(audit["frontiers_protected"], 1);

    // The exact Reading List authority blocks #361 and leaves X-Men #80
    // eligible.
    let validated =
        option_inputs::load_option_inputs_contained(&state, AuthenticatedUser::for_test(9101))
            .await
            .expect("validated Reading List inputs");
    let eligible: Vec<i32> = validated
        .eligible_frontiers()
        .expect("eligibility")
        .into_iter()
        .map(|frontier| frontier.issue_id)
        .collect();
    assert!(!eligible.contains(&9029), "UXM #361 must stay blocked");
    assert!(eligible.contains(&9201), "X-Men #80 must remain eligible");
}

#[test]
fn projection_lookups_materialize_only_the_referenced_ids() {
    // Round-5 upstream bound: with 2005 owned issues/threads/lists, the
    // projection lookups materialize only the referenced ids. Restoring
    // the unbounded full maps makes these key sets grow and fails here.
    let mut source = inputs();
    for offset in 0..2000i32 {
        source.core.threads.push(ReadingThread {
            id: 10_000 + offset,
            status: "active".into(),
            title: format!("Filler {offset}"),
        });
        source.core.issues.push(ReadingIssue {
            id: 800_000 + offset,
            thread_id: 10_000 + offset,
            position: 1,
            status: "unread".into(),
            issue_number: "1".into(),
            on_sale_date: None,
        });
        source.lists.push(ReadingList {
            list_id: 20_000 + offset,
            mode: "loose".into(),
            name: format!("Filler List {offset}"),
            entries: vec![],
            overlap_decisions: vec![],
        });
    }
    let (issues, titles) = issue_lookup(
        &source,
        &std::collections::HashSet::from([11]),
        &std::collections::HashSet::new(),
    );
    assert_eq!(issues.keys().copied().collect::<Vec<_>>(), vec![11]);
    assert_eq!(titles.keys().copied().collect::<Vec<_>>(), vec![8]);
    let lists = list_lookup(&source, &std::collections::HashSet::from([21_999]));
    assert_eq!(lists.keys().copied().collect::<Vec<_>>(), vec![21_999]);
}
