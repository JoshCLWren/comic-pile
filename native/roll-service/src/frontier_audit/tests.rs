use super::*;
use crate::option_inputs::{OverlapDecision, Prerequisite, ReadingEntry, ReadingList};
use crate::reading_constraints::ValidatedReadingInputs;
use crate::reading_inputs::{
    CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility,
};
use std::collections::BTreeSet;

/// The issue #4198 fixture chain:
/// `UXM #360 (read) -> X-Men #80 (unread) -> X-Men #1/2 (unread) -> UXM #361 (unread)`.
/// UXM #361 is the Uncanny X-Men frontier; X-Men #80 is the X-Men frontier.
fn fixture_inputs() -> OptionInputs {
    OptionInputs {
        core: CoreReadingInputs {
            threads: vec![
                ReadingThread {
                    id: 305,
                    status: "active".into(),
                    title: "Uncanny X-Men".into(),
                },
                ReadingThread {
                    id: 306,
                    status: "active".into(),
                    title: "X-Men".into(),
                },
            ],
            issues: vec![
                ReadingIssue {
                    id: 2028,
                    thread_id: 305,
                    position: 1,
                    status: "read".into(),
                    issue_number: "360".into(),
                    on_sale_date: None,
                },
                ReadingIssue {
                    id: 2029,
                    thread_id: 305,
                    position: 2,
                    status: "unread".into(),
                    issue_number: "361".into(),
                    on_sale_date: None,
                },
                ReadingIssue {
                    id: 2101,
                    thread_id: 306,
                    position: 1,
                    status: "unread".into(),
                    issue_number: "80".into(),
                    on_sale_date: None,
                },
                ReadingIssue {
                    id: 2102,
                    thread_id: 306,
                    position: 2,
                    status: "unread".into(),
                    issue_number: "1/2".into(),
                    on_sale_date: None,
                },
            ],
            stored: vec![
                StoredThreadEligibility {
                    thread_id: 305,
                    next_issue_id: Some(2029),
                    is_blocked: false,
                    queue_position: 1,
                },
                StoredThreadEligibility {
                    thread_id: 306,
                    next_issue_id: Some(2101),
                    is_blocked: false,
                    queue_position: 2,
                },
            ],
        },
        thread_volumes: BTreeMap::new(),
        lists: vec![ReadingList {
            list_id: 7,
            mode: "loose".into(),
            name: "90s crossovers".into(),
            entries: vec![ReadingEntry {
                issue_id: 2029,
                gate: "none".into(),
                skipped: false,
            }],
            overlap_decisions: vec![] as Vec<OverlapDecision>,
        }],
        prerequisites: vec![],
        excluded_issue_ids: BTreeSet::new(),
        ..Default::default()
    }
}

/// An inert converted edge from the issue: `X-Men #1/2 -> UXM #361`.
/// Converted rows remain audit evidence; unknown-historical rows are enforced.
fn legacy_edge() -> LegacyDependencyRow {
    LegacyDependencyRow {
        id: 1860,
        source_issue_id: 2102,
        target_issue_id: 2029,
        origin: Some("converted".into()),
        classification: None,
        provenance: Some("legacy evidence".into()),
        note: None,
        source_owned: true,
    }
}

fn evidence(rows: Vec<LegacyDependencyRow>) -> LegacyDependencyEvidence {
    LegacyDependencyEvidence::from_rows(rows)
}

fn validated(inputs: OptionInputs) -> ValidatedReadingInputs {
    ValidatedReadingInputs::contained(inputs, &BTreeMap::from([(7, "90s crossovers".to_string())]))
        .expect("fixture inputs validate")
}

#[test]
fn unknown_historical_prerequisite_stays_enforced_without_fabricated_reader_origin() {
    let mut inputs = fixture_inputs();
    inputs.prerequisites.push(Prerequisite {
        prerequisite_id: 1860,
        source_issue_id: 2102,
        target_issue_id: 2029,
        origin: "unknown".into(),
        provenance: vec!["historical classification unknown".into()],
    });
    let validated = validated(inputs.clone());
    let eligible: Vec<i32> = validated
        .eligible_frontiers()
        .expect("eligibility")
        .into_iter()
        .map(|frontier| frontier.issue_id)
        .collect();
    assert!(
        !eligible.contains(&2029),
        "UXM #361 must be blocked by enforced unknown-historical prerequisite"
    );
    assert!(eligible.contains(&2101), "X-Men #80 stays eligible");

    let report = audit_frontiers(&inputs, &validated, &evidence(vec![]));
    assert!(report.findings.is_empty());
    assert_eq!(report.frontiers_protected, 1);
    assert_eq!(report.unprotected_frontiers, 0);
    assert_eq!(report.actionable_reader_prerequisites, 1);
    assert_eq!(report.inert_evidence_rows, 0);
}

#[test]
fn authored_prerequisite_protects_frontier_and_leaves_other_thread_eligible() {
    let mut inputs = fixture_inputs();
    inputs.prerequisites.push(Prerequisite {
        prerequisite_id: 9001,
        source_issue_id: 2102,
        target_issue_id: 2029,
        origin: "reader".into(),
        provenance: vec!["Reader-authored through the Dependency Builder".to_string()],
    });
    let validated = validated(inputs.clone());
    let eligible: Vec<i32> = validated
        .eligible_frontiers()
        .expect("eligibility")
        .into_iter()
        .map(|frontier| frontier.issue_id)
        .collect();
    // Reading List blocks #361 until the authored prerequisite is read; the
    // unrelated X-Men frontier stays eligible.
    assert!(
        !eligible.contains(&2029),
        "UXM #361 must be blocked after authoring"
    );
    assert!(eligible.contains(&2101), "X-Men #80 must remain eligible");

    let report = audit_frontiers(&inputs, &validated, &evidence(vec![legacy_edge()]));
    assert!(
        report.findings.is_empty(),
        "a protected frontier must never be reported"
    );
    assert_eq!(report.actionable_reader_prerequisites, 1);
    assert_eq!(report.frontiers_protected, 1);
    assert_eq!(report.unprotected_frontiers, 0);
}

#[test]
fn actionable_and_inert_rows_are_differentiated() {
    let inputs = fixture_inputs();
    let validated = validated(inputs.clone());
    let legacy = vec![
        legacy_edge(),
        LegacyDependencyRow {
            id: 1861,
            source_issue_id: 2102,
            target_issue_id: 2029,
            origin: Some("converted".to_string()),
            classification: None,
            provenance: None,
            note: Some("cbl-order:legacy-materialization".to_string()),
            source_owned: true,
        },
        LegacyDependencyRow {
            id: 1862,
            source_issue_id: 2102,
            target_issue_id: 2029,
            origin: Some("converted".to_string()),
            classification: None,
            provenance: None,
            note: Some("canonical:rule:31".to_string()),
            source_owned: true,
        },
        LegacyDependencyRow {
            id: 1863,
            source_issue_id: 2102,
            target_issue_id: 2029,
            origin: Some("converted".to_string()),
            classification: Some("C".to_string()),
            provenance: Some("generation evidence".to_string()),
            note: None,
            source_owned: true,
        },
    ];
    let report = audit_frontiers(&inputs, &validated, &evidence(legacy.clone()));
    assert_eq!(report.actionable_reader_prerequisites, 0);
    assert_eq!(report.inert_evidence_rows, 4);
    assert_eq!(
        report.inert_evidence_counts.get("archival_cbl_order"),
        Some(&1)
    );
    assert_eq!(
        report.inert_evidence_counts.get("compiled_rule_adjacency"),
        Some(&1)
    );
    assert_eq!(
        report
            .inert_evidence_counts
            .get("converted_classification_c"),
        Some(&1)
    );
    assert_eq!(
        report.inert_evidence_counts.get("uncertain_source_data"),
        Some(&1)
    );
    let finding = &report.findings[0];
    let classes: Vec<&str> = finding
        .legacy_evidence
        .iter()
        .map(|edge| edge.evidence_class.as_str())
        .collect();
    assert!(classes.contains(&"archival_cbl_order"));
    assert!(classes.contains(&"compiled_rule_adjacency"));
    assert!(classes.contains(&"converted_classification_c"));
    assert!(classes.contains(&"uncertain_source_data"));
}

#[test]
fn foreign_source_keeps_ids_but_never_metadata() {
    let inputs = fixture_inputs();
    let validated = validated(inputs.clone());
    let foreign = LegacyDependencyRow {
        id: 1864,
        source_issue_id: 101875,
        target_issue_id: 2029,
        origin: None,
        classification: None,
        provenance: None,
        note: None,
        source_owned: false,
    };
    let report = audit_frontiers(&inputs, &validated, &evidence(vec![foreign]));
    let edge = &report.findings[0].legacy_evidence[0];
    assert!(!edge.source_owned);
    assert_eq!(edge.source_issue_id, 101875);
    assert!(edge.source_issue_number.is_none());
    assert!(edge.source_series_title.is_none());
    assert!(edge.source_status.is_none());
}

#[test]
fn findings_are_bounded_and_omissions_counted() {
    // One gap per frontier: 45 extra independent threads plus the fixture
    // chain's UXM frontier, so 46 findings collapse to the 40 reported.
    let extra_threads = 45usize;
    let mut inputs = fixture_inputs();
    let mut legacy = vec![legacy_edge()];
    for offset in 0..extra_threads {
        let thread_id = 1000 + i32::try_from(offset).unwrap_or(i32::MAX);
        let source_id = 4000 + i32::try_from(offset * 2).unwrap_or(i32::MAX);
        let target_id = source_id + 1;
        inputs.core.threads.push(ReadingThread {
            id: thread_id,
            status: "active".into(),
            title: format!("Series {offset}"),
        });
        inputs.core.issues.push(ReadingIssue {
            id: source_id,
            thread_id,
            position: 1,
            status: "unread".into(),
            issue_number: "1".into(),
            on_sale_date: None,
        });
        inputs.core.issues.push(ReadingIssue {
            id: target_id,
            thread_id,
            position: 2,
            status: "unread".into(),
            issue_number: "2".into(),
            on_sale_date: None,
        });
        inputs.core.stored.push(StoredThreadEligibility {
            thread_id,
            next_issue_id: Some(source_id),
            is_blocked: false,
            queue_position: i32::try_from(3 + offset).unwrap_or(i32::MAX),
        });
        legacy.push(LegacyDependencyRow {
            id: 3000 + i32::try_from(offset).unwrap_or(i32::MAX),
            source_issue_id: target_id,
            target_issue_id: source_id,
            origin: None,
            classification: None,
            provenance: None,
            note: None,
            source_owned: true,
        });
    }
    let validated = validated(inputs.clone());
    let report = audit_frontiers(&inputs, &validated, &evidence(legacy.clone()));
    let expected_gaps = MAX_REPORTED_FINDINGS + 6;
    assert_eq!(report.findings.len(), MAX_REPORTED_FINDINGS);
    assert_eq!(report.findings_omitted, 6);
    assert_eq!(report.inert_evidence_rows, expected_gaps);
    assert_eq!(report.unprotected_frontiers, expected_gaps);
    assert_eq!(report.frontiers_examined, expected_gaps + 1);
}

#[test]
fn unknown_provenance_collection_stops_at_the_cap_before_scanning_all_rows() {
    let mut inputs = fixture_inputs();
    for offset in 0..100i32 {
        inputs.prerequisites.push(Prerequisite {
            prerequisite_id: 5000 + offset,
            source_issue_id: 2102,
            target_issue_id: 2029,
            origin: "unknown".into(),
            provenance: vec!["historical classification unknown".into()],
        });
    }
    let (rows, examined) = unknown_provenance_prerequisites(&inputs);
    assert_eq!(rows.len(), 40, "reported unknown prerequisites cap at 40");
    assert_eq!(
        examined, 40,
        "collection stops at the cap instead of scanning all 100 rows"
    );

    let validated = validated(inputs.clone());
    let report = audit_frontiers(&inputs, &validated, &evidence(vec![]));
    assert_eq!(report.unknown_provenance_prerequisites.len(), 40);
}

#[test]
fn per_finding_evidence_collection_stops_at_the_cap_before_mapping() {
    let inputs = fixture_inputs();
    let validated = validated(inputs.clone());
    let legacy: Vec<LegacyDependencyRow> = (0..100i32)
        .map(|offset| LegacyDependencyRow {
            id: 6000 + offset,
            source_issue_id: 2102,
            target_issue_id: 2029,
            origin: Some("converted".into()),
            classification: Some("C".into()),
            provenance: None,
            note: None,
            source_owned: true,
        })
        .collect();
    let (indexed, examined) = index_legacy_evidence(&legacy);
    assert_eq!(
        indexed[&2029].len(),
        40,
        "indexing stops collecting per target at the cap, before mapping"
    );
    assert_eq!(examined, 100, "all 100 rows examined, under the total cap");

    let report = audit_frontiers(&inputs, &validated, &evidence(legacy.clone()));
    assert_eq!(report.findings.len(), 1);
    assert_eq!(
        report.findings[0].legacy_evidence.len(),
        40,
        "one finding maps at most the capped evidence set"
    );
    assert_eq!(report.inert_evidence_rows, 100);
}

#[test]
fn legacy_evidence_examination_stops_at_the_total_cap() {
    // 1700 rows into one frontier: indexing/counting must stop examining
    // at the literal total budget (40 findings x 40 evidence = 1600)
    // instead of building an unbounded target map or counting all rows,
    // and the report must name the 100 omitted rows.
    let inputs = fixture_inputs();
    let validated = validated(inputs.clone());
    let legacy: Vec<LegacyDependencyRow> = (0..1700i32)
        .map(|offset| LegacyDependencyRow {
            id: 7000 + offset,
            source_issue_id: 2102,
            target_issue_id: 2029,
            origin: Some("converted".into()),
            classification: Some("C".into()),
            provenance: None,
            note: None,
            source_owned: true,
        })
        .collect();
    let (indexed, examined) = index_legacy_evidence(&legacy);
    assert_eq!(
        examined, 1600,
        "indexing stops examining at the literal total cap"
    );
    assert_eq!(indexed[&2029].len(), 40);

    let report = audit_frontiers(&inputs, &validated, &evidence(legacy));
    assert_eq!(report.inert_evidence_rows, 1600);
    assert_eq!(report.inert_evidence_omitted, 100);
    assert!(report.inert_evidence_truncated);
    assert_eq!(report.findings[0].legacy_evidence.len(), 40);
}

#[test]
fn excluded_or_protected_frontiers_are_not_examined_as_unprotected() {
    let mut inputs = fixture_inputs();
    // Excluding the frontier removes it from the live candidate set.
    inputs.excluded_issue_ids.insert(2029);
    let validated = validated(inputs.clone());
    let report = audit_frontiers(&inputs, &validated, &evidence(vec![legacy_edge()]));
    assert!(report.findings.is_empty());
    assert_eq!(report.frontiers_examined, 1);
    assert_eq!(report.frontiers_protected, 0);
    assert_eq!(report.unprotected_frontiers, 0);
}
