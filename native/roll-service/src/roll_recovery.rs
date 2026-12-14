//! Bounded blocked-roll recovery guidance for the native prerequisite switch.
//!
//! `POST /api/v2/roll/switch-prerequisite` re-derives the current recovery
//! recommendations from the same authoritative Reading List graph so a client
//! cannot accept a stale prerequisite, and returns the refreshed guidance in
//! its 409 conflict detail. The Roll page builds its own recovery card from the
//! scoped dependency resources; this module only serves the switch.
use crate::{option_inputs, ApiError};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Bounded recovery guidance for a blocked pending issue.
///
/// The envelope is typed; each nested blocker/chain/diagnostic entry is the
/// bounded JSON node shape the switch conflict detail has always carried.
#[derive(Debug, Serialize)]
pub struct RollRecovery {
    pub original_thread_id: i32,
    pub original_thread_title: String,
    pub direct_blockers: Vec<Value>,
    pub readable_prerequisites: Vec<Value>,
    pub chains: Vec<Vec<Value>>,
    pub diagnostics: Vec<Value>,
}

fn recovery_label(inputs: &option_inputs::OptionInputs, issue_id: i32) -> String {
    let Some(issue) = inputs.core.issues.iter().find(|issue| issue.id == issue_id) else {
        return "Required issue".into();
    };
    let title = inputs
        .core
        .threads
        .iter()
        .find(|thread| thread.id == issue.thread_id)
        .map(|thread| thread.title.as_str())
        .unwrap_or("Required issue");
    format!("{title} #{}", issue.issue_number)
}

/// Report bounded recovery walks so the UI never treats an incomplete chain
/// as an unavailable prerequisite. These codes match the Python response.
fn recovery_diagnostic(
    diagnostics: &mut Vec<Value>,
    code: &str,
    issue_id: i32,
    limit: Option<usize>,
) {
    let diagnostic = json!({
        "code": code,
        "node_type": "issue",
        "node_id": issue_id,
        "limit": limit
    });
    if !diagnostics.contains(&diagnostic) {
        diagnostics.push(diagnostic);
    }
}

fn recovery_chains(
    issue_id: i32,
    edges: &[crate::reading_constraints::ConstraintEdge],
    inputs: &option_inputs::OptionInputs,
    readable: &HashSet<i32>,
    ancestors: &HashSet<i32>,
    depth: usize,
    diagnostics: &mut Vec<Value>,
) -> Vec<Vec<Value>> {
    let label = recovery_label(inputs, issue_id);
    let node = json!({
        "node_type": "issue",
        "node_id": issue_id,
        "label": label,
        "is_readable": readable.contains(&issue_id)
    });
    if ancestors.contains(&issue_id) {
        recovery_diagnostic(diagnostics, "cycle_detected", issue_id, None);
        return vec![vec![node]];
    }
    if depth >= 32 {
        recovery_diagnostic(diagnostics, "depth_limit_exceeded", issue_id, Some(32));
        return vec![vec![node]];
    }
    let upstream: Vec<i32> = edges
        .iter()
        .filter(|edge| edge.target_issue_id == issue_id)
        .map(|edge| edge.source_issue_id)
        .collect();
    if upstream.is_empty() {
        return vec![vec![node]];
    }
    let mut visited = ancestors.clone();
    visited.insert(issue_id);
    let mut result = Vec::new();
    for source in upstream {
        for tail in recovery_chains(
            source,
            edges,
            inputs,
            readable,
            &visited,
            depth + 1,
            diagnostics,
        ) {
            let mut chain = vec![node.clone()];
            chain.extend(tail);
            result.push(chain);
            if result.len() >= 500 {
                recovery_diagnostic(diagnostics, "node_limit_exceeded", issue_id, Some(500));
                return result;
            }
        }
    }
    result
}

/// Keep the existing pending roll intact. Explain only real blocked frontiers,
/// with actionable leaf issues derived from the *same* authoritative graph.
pub(crate) fn pending_roll_recovery(
    validated: &crate::reading_constraints::ValidatedReadingInputs,
    pending_thread_id: Option<i32>,
    excluded: &HashSet<i32>,
    candidates: &[crate::reading_constraints::EligibleFrontier],
) -> Result<Option<RollRecovery>, ApiError> {
    let Some(thread_id) = pending_thread_id else {
        return Ok(None);
    };
    let inputs = validated.inputs();
    let mut pending_issues: Vec<_> = inputs
        .core
        .issues
        .iter()
        .filter(|issue| {
            issue.thread_id == thread_id
                && issue.status == "unread"
                && !inputs.excluded_issue_ids.contains(&issue.id)
        })
        .collect();
    pending_issues.sort_by_key(|issue| (issue.position, issue.id));
    let Some(target) = pending_issues.first() else {
        return Ok(None);
    };
    let edges = validated.unsatisfied_edges().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Invalid native Roll response".to_string())
    })?;
    let direct: Vec<_> = edges
        .iter()
        .filter(|edge| edge.target_issue_id == target.id)
        .take(500)
        .collect();
    if direct.is_empty() {
        return Ok(None);
    }
    let readable: HashSet<i32> = candidates
        .iter()
        .filter(|candidate| !excluded.contains(&candidate.thread_id))
        .map(|candidate| candidate.issue_id)
        .collect();
    let mut blockers = Vec::new();
    let mut chains = Vec::new();
    let mut recommended = Vec::new();
    let mut diagnostics = Vec::new();
    let mut visited = HashSet::new();
    for edge in direct {
        let source = edge.source_issue_id;
        let label = recovery_label(inputs, source);
        blockers.push(json!({
            "rule_id": Value::Null,
            "source_type": "issue",
            "source_id": source,
            "source_label": label,
            "satisfaction_type": "item_read",
            "blocker_type": "item_unread",
            "satisfied": false,
            "causing_issue_ids": [source],
            "causing_member_issue_ids": [],
            "unread_issue_details": [{"issue_id": source, "label": label}],
            "note": edge.origin
        }));
        if visited.insert(source) {
            recommended.push(json!({
                "node_type": "issue", "node_id": source,
                "label": label, "is_readable": readable.contains(&source)
            }));
        }
        for chain in recovery_chains(
            source,
            &edges,
            inputs,
            &readable,
            &HashSet::new(),
            0,
            &mut diagnostics,
        ) {
            for node in &chain {
                let issue_id = node
                    .get("node_id")
                    .and_then(Value::as_i64)
                    .unwrap_or_default() as i32;
                if node.get("is_readable").and_then(Value::as_bool) == Some(true)
                    && visited.insert(issue_id)
                {
                    recommended.push(node.clone());
                }
            }
            chains.push(chain);
            if chains.len() >= 500 {
                recovery_diagnostic(&mut diagnostics, "node_limit_exceeded", source, Some(500));
                break;
            }
        }
    }
    let title = inputs
        .core
        .threads
        .iter()
        .find(|thread| thread.id == thread_id)
        .map(|thread| thread.title.as_str())
        .unwrap_or("Selected series");
    Ok(Some(RollRecovery {
        original_thread_id: thread_id,
        original_thread_title: title.to_string(),
        direct_blockers: blockers,
        readable_prerequisites: recommended,
        chains,
        diagnostics,
    }))
}

#[cfg(test)]
mod recovery_diagnostic_tests {
    use super::recovery_chains;
    use crate::{
        option_inputs::OptionInputs,
        reading_constraints::ConstraintEdge,
        reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread},
    };
    use std::collections::{BTreeMap, BTreeSet, HashSet};

    fn inputs() -> OptionInputs {
        OptionInputs {
            core: CoreReadingInputs {
                threads: vec![ReadingThread {
                    id: 7,
                    status: "active".into(),
                    title: "Test Series".into(),
                }],
                issues: (1..=40)
                    .map(|id| ReadingIssue {
                        id,
                        thread_id: 7,
                        position: id,
                        status: "unread".into(),
                        issue_number: id.to_string(),
                        on_sale_date: None,
                    })
                    .collect(),
                stored: vec![],
            },
            thread_volumes: BTreeMap::new(),
            lists: vec![],
            prerequisites: vec![],
            excluded_issue_ids: BTreeSet::new(),
            unresolved: vec![],
            roll_tag_filter: None,
            roll_filter_issue_tag_hits: std::collections::BTreeMap::new(),
            as_of_date: None,
        }
    }

    fn edge(source: i32, target: i32) -> ConstraintEdge {
        ConstraintEdge {
            source_issue_id: source,
            target_issue_id: target,
            origin: "reading_order".into(),
            prerequisite_origin: None,
            provenance: vec![],
            list_id: None,
        }
    }

    #[test]
    fn long_recovery_chain_warns_instead_of_silently_hiding_readable_leaves() {
        let inputs = inputs();
        let edges: Vec<_> = (1..=34).map(|id| edge(id + 1, id)).collect();
        let mut diagnostics = vec![];
        let chains = recovery_chains(
            1,
            &edges,
            &inputs,
            &HashSet::new(),
            &HashSet::new(),
            0,
            &mut diagnostics,
        );
        assert_eq!(chains.len(), 1);
        assert_eq!(chains[0].len(), 33);
        assert_eq!(
            diagnostics,
            vec![serde_json::json!({
                "code": "depth_limit_exceeded",
                "node_type": "issue",
                "node_id": 33,
                "limit": 32
            })]
        );
    }

    #[test]
    fn ordinary_recovery_is_warning_free_but_cycles_report_diagnostics() {
        let inputs = inputs();
        let mut diagnostics = vec![];
        let chains = recovery_chains(
            1,
            &[edge(2, 1)],
            &inputs,
            &HashSet::from([2]),
            &HashSet::new(),
            0,
            &mut diagnostics,
        );
        assert!(diagnostics.is_empty());
        assert_eq!(chains[0].len(), 2);
        assert_eq!(chains[0][1]["is_readable"], true);

        let chains = recovery_chains(
            1,
            &[edge(2, 1), edge(1, 2)],
            &inputs,
            &HashSet::new(),
            &HashSet::new(),
            0,
            &mut diagnostics,
        );
        assert_eq!(chains[0].len(), 3);
        assert_eq!(diagnostics[0]["code"], "cycle_detected");
        assert_eq!(diagnostics[0]["node_id"], 1);
        assert_eq!(diagnostics[0]["limit"], serde_json::Value::Null);
    }
}
