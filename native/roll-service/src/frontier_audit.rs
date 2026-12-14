//! Read-only Reading List frontier audit (#4198).
//!
//! Identifies the current unread frontier of every active queued Thread that
//! Reading List would offer today while an inert legacy or converted `dependencies`
//! row into that frontier from an incomplete source still records possible
//! reader intent. The report exists so a human can decide — manually — whether
//! a reader-authored prerequisite should be authored; it is never an execution
//! input:
//!
//! * Reader-authored (`origin='reader'`) and unknown-historical (`origin IS NULL`,
//!   unknown provenance) prerequisites are enforced execution constraints.
//!   Unknown historical prerequisites stay enforced without fabricated reader
//!   origins. Converted dependency rows remain inert evidence, exactly as #2366
//!   and #3676 require.
//! * Nothing is blocked, promoted, retired or authored by this module, and no
//!   blanket conversion of the converted/legacy rows is suggested: findings
//!   name single rows and recommend manual review only.
//! * The frontier set comes from
//!   [`ValidatedReadingInputs::frontier_blockers`], the same Reading List authority
//!   Roll, Queue and the reading-boundary resources consume, so a frontier
//!   that any actionable constraint protects is never reported.
#![forbid(unsafe_code)]

use crate::{
    option_inputs::{LegacyDependencyRow, OptionInputs},
    reading_constraints::ValidatedReadingInputs,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Fixed recommendation carried by every finding: a human decides, not Roll.
pub const RECOMMEND_MANUAL_REVIEW: &str = "manual_review";

/// Report-only disclaimer. Converted rows stay inert (#2366, #3676); unknown-historical
/// prerequisites stay enforced without fabricated reader origins.
pub const AUDIT_NOTE: &str = "Read-only evidence for manual review. Findings never block, \
promote or author prerequisites, and no blanket promotion of converted rows is suggested; \
reader-authored and unknown-historical prerequisites have execution authority, while converted \
rows remain inert (#2366, #3676, #5993). Review each finding against present reader intent \
before any owner-approved data repair.";

/// Upper bound on findings in one response, mirroring the cycle reporting cap.
pub const MAX_REPORTED_FINDINGS: usize = 40;

/// Upper bound on unknown-provenance prerequisites reported (and
/// fingerprinted) in one response. Collection stops at this cap before
/// mapping the remaining rows.
pub(crate) const MAX_UNKNOWN_PROVENANCE_REPORTED: usize = 40;

/// Upper bound on legacy evidence edges collected into one finding.
/// Indexing stops collecting per target at this cap, before any row is
/// mapped into an evidence edge.
pub(crate) const MAX_EVIDENCE_PER_FINDING: usize = 40;

/// Upper bound on list memberships mapped into one finding.
const MAX_MEMBERSHIPS_PER_FINDING: usize = 40;

/// One owned Reading List placement of the frontier issue, with its gate.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AuditListMembership {
    pub list_id: i32,
    pub list_name: String,
    pub mode: String,
    pub gate: String,
    pub skipped: bool,
}

/// One inert legacy/converted dependency row into the frontier.
///
/// Source metadata is included only for issues the reader owns; a foreign
/// source keeps its stable row and issue identifiers but never a title,
/// number or status.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AuditEvidenceEdge {
    pub dependency_id: i32,
    pub source_issue_id: i32,
    pub target_issue_id: i32,
    pub source_owned: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_issue_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_series_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classification: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provenance: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub evidence_class: String,
}

/// One unprotected current unread frontier with its inert evidence.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct FrontierAuditFinding {
    pub thread_id: i32,
    pub thread_title: String,
    pub frontier_issue_id: i32,
    pub frontier_issue_number: String,
    pub frontier_status: String,
    /// Owned Reading List placements of the frontier issue and their gates.
    pub list_memberships: Vec<AuditListMembership>,
    /// Inert dependency rows into this frontier from an incomplete source.
    pub legacy_evidence: Vec<AuditEvidenceEdge>,
    pub recommendation: String,
}

/// A remaining unknown-provenance prerequisite included in the preflight receipt.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct UnknownProvenancePrerequisite {
    pub prerequisite_id: i32,
    pub source_issue_id: i32,
    pub target_issue_id: i32,
    pub origin: String,
    pub provenance: Vec<String>,
}

/// The complete read-only audit response for one owner.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct FrontierAuditReport {
    /// Live frontiers examined (active queued Threads, one next unread each).
    pub frontiers_examined: usize,
    /// Examined frontiers an actionable Reading List constraint currently blocks
    /// (reader prerequisite or list order).
    pub frontiers_protected: usize,
    /// Examined frontiers with no actionable Reading List constraint while inert
    /// legacy evidence records possible reader intent: the reported gaps.
    pub unprotected_frontiers: usize,
    /// The gap findings, bounded at [`MAX_REPORTED_FINDINGS`].
    pub findings: Vec<FrontierAuditFinding>,
    /// Findings beyond [`MAX_REPORTED_FINDINGS`] omitted from `findings`.
    pub findings_omitted: usize,
    /// Enforced prerequisites currently loaded with execution authority
    /// (reader-authored and unknown-historical).
    pub actionable_reader_prerequisites: usize,
    /// Inert dependency rows examined (owned unread target, incomplete source).
    pub inert_evidence_rows: usize,
    /// Those rows grouped by evidence class.
    pub inert_evidence_counts: BTreeMap<String, usize>,
    /// Remaining unknown-provenance prerequisites still enforced without fabricated
    /// reader origins. This is the official planner preflight receipt input.
    #[serde(default)]
    pub unknown_provenance_prerequisites: Vec<UnknownProvenancePrerequisite>,
    /// Stable fingerprint of `unknown_provenance_prerequisites` for the preflight receipt.
    #[serde(default)]
    pub unknown_provenance_fingerprint: String,
    /// Report-only disclaimer; the audit is never an execution input.
    pub note: String,
}

/// Classify one inert dependency row for the manual review report.
///
/// Reader-authored rows never reach this function (the diagnostics loader
/// excludes `origin='reader'`). The vocabulary follows the Reading List ADR
/// and `docs/DEPENDENCY_PROVENANCE_CENSUS.md`: archival `cbl-order:`
/// materializations, compiled `canonical:rule:` adjacency, converted
/// classifications A-D, and everything else as uncertain source data.
pub fn evidence_class(row: &LegacyDependencyRow) -> &'static str {
    if let Some(note) = row.note.as_deref() {
        if note.starts_with("cbl-order:") {
            return "archival_cbl_order";
        }
        if note.starts_with("canonical:rule:") || note.starts_with("canonical:rule-backfill:") {
            return "compiled_rule_adjacency";
        }
    }
    match (row.origin.as_deref(), row.classification.as_deref()) {
        (Some("converted"), Some("A")) => "converted_classification_a",
        (Some("converted"), Some("B")) => "converted_classification_b",
        (Some("converted"), Some("C")) => "converted_classification_c",
        (Some("converted"), Some("D")) => "converted_classification_d",
        (Some("converted"), _) => "uncertain_source_data",
        (None, _) => "legacy_canonical_unclassified",
        (Some(_), _) => "uncertain_source_data",
    }
}

/// Collect at most [`MAX_UNKNOWN_PROVENANCE_REPORTED`] unknown-provenance
/// prerequisites, stopping the scan as soon as the cap is filled. Returns
/// the reported rows and how many prerequisites were examined before
/// stopping, so tests can prove the scan halts at the bound instead of
/// materializing every unknown row and truncating afterwards.
fn unknown_provenance_prerequisites(
    inputs: &OptionInputs,
) -> (Vec<UnknownProvenancePrerequisite>, usize) {
    let mut rows: Vec<UnknownProvenancePrerequisite> =
        Vec::with_capacity(MAX_UNKNOWN_PROVENANCE_REPORTED);
    let mut examined = 0usize;
    for prerequisite in &inputs.prerequisites {
        if rows.len() >= MAX_UNKNOWN_PROVENANCE_REPORTED {
            break;
        }
        examined = examined.saturating_add(1);
        if prerequisite.origin != "unknown" {
            continue;
        }
        rows.push(UnknownProvenancePrerequisite {
            prerequisite_id: prerequisite.prerequisite_id,
            source_issue_id: prerequisite.source_issue_id,
            target_issue_id: prerequisite.target_issue_id,
            origin: prerequisite.origin.clone(),
            provenance: prerequisite.provenance.clone(),
        });
    }
    rows.sort_by_key(|row| {
        (
            row.prerequisite_id,
            row.source_issue_id,
            row.target_issue_id,
        )
    });
    (rows, examined)
}

/// Group legacy evidence rows by target issue, collecting at most
/// [`MAX_EVIDENCE_PER_FINDING`] rows per target. The per-target cap is
/// enforced here, before any row is mapped into an evidence edge, so an
/// oversized evidence set costs one bounded pass instead of a full scan
/// per frontier plus unbounded mapping.
fn index_legacy_evidence(
    legacy: &[LegacyDependencyRow],
) -> BTreeMap<i32, Vec<&LegacyDependencyRow>> {
    let mut by_target: BTreeMap<i32, Vec<&LegacyDependencyRow>> = BTreeMap::new();
    for row in legacy {
        let evidence = by_target.entry(row.target_issue_id).or_default();
        if evidence.len() < MAX_EVIDENCE_PER_FINDING {
            evidence.push(row);
        }
    }
    by_target
}

fn unknown_provenance_fingerprint(rows: &[UnknownProvenancePrerequisite]) -> String {
    let mut hasher = Sha256::new();
    for row in rows {
        hasher.update(row.prerequisite_id.to_be_bytes());
        hasher.update([0]);
        hasher.update(row.source_issue_id.to_be_bytes());
        hasher.update([0]);
        hasher.update(row.target_issue_id.to_be_bytes());
        hasher.update([0]);
        hasher.update(row.origin.as_bytes());
        hasher.update([0]);
        for value in &row.provenance {
            hasher.update(value.as_bytes());
            hasher.update([0]);
        }
        hasher.update([1]);
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Audit the validated Reading List inputs against the inert legacy evidence.
///
/// Pure and read-only: nothing in this function mutates state, and the report
/// never feeds eligibility. A frontier protected by any actionable Reading List
/// constraint (reader prerequisite or list order) is never reported.
pub fn audit_frontiers(
    inputs: &OptionInputs,
    validated: &ValidatedReadingInputs,
    legacy: &[LegacyDependencyRow],
) -> FrontierAuditReport {
    let (unknown_provenance_prerequisites, _unknown_examined) =
        unknown_provenance_prerequisites(inputs);
    let unknown_provenance_fingerprint =
        unknown_provenance_fingerprint(&unknown_provenance_prerequisites);
    // Validated inputs cannot fail here; fail closed to an empty report
    // rather than guessing at frontiers.
    let Ok(frontiers) = validated.frontier_blockers() else {
        return FrontierAuditReport {
            frontiers_examined: 0,
            frontiers_protected: 0,
            unprotected_frontiers: 0,
            findings: vec![],
            findings_omitted: 0,
            actionable_reader_prerequisites: inputs.prerequisites.len(),
            inert_evidence_rows: legacy.len(),
            inert_evidence_counts: count_classes(legacy),
            unknown_provenance_prerequisites,
            unknown_provenance_fingerprint,
            note: AUDIT_NOTE.to_string(),
        };
    };

    let titles: BTreeMap<i32, String> = inputs
        .core
        .threads
        .iter()
        .map(|thread| (thread.id, thread.title.clone()))
        .collect();
    let issues: BTreeMap<i32, &crate::reading_inputs::ReadingIssue> = inputs
        .core
        .issues
        .iter()
        .map(|issue| (issue.id, issue))
        .collect();

    let evidence_by_target = index_legacy_evidence(legacy);
    let mut findings = Vec::with_capacity(MAX_REPORTED_FINDINGS);
    let mut findings_omitted = 0usize;
    let mut protected = 0usize;
    let mut gaps = 0usize;
    for frontier in &frontiers {
        if !frontier.unsatisfied.is_empty() {
            // An actionable Reading List constraint protects this frontier.
            protected += 1;
            continue;
        }
        let Some(evidence) = evidence_by_target
            .get(&frontier.issue_id)
            .filter(|rows| !rows.is_empty())
        else {
            continue;
        };
        gaps += 1;
        let Some(frontier_issue) = issues.get(&frontier.issue_id) else {
            continue;
        };
        // Findings past the reporting cap are counted, never built: past
        // this point the loop only counts protected/gap frontiers.
        if findings.len() >= MAX_REPORTED_FINDINGS {
            findings_omitted += 1;
            continue;
        }
        let list_memberships = inputs
            .lists
            .iter()
            .filter_map(|list| {
                list.entries
                    .iter()
                    .find(|entry| entry.issue_id == frontier.issue_id)
                    .map(|entry| AuditListMembership {
                        list_id: list.list_id,
                        list_name: list.name.clone(),
                        mode: list.mode.clone(),
                        gate: entry.gate.clone(),
                        skipped: entry.skipped,
                    })
            })
            .take(MAX_MEMBERSHIPS_PER_FINDING)
            .collect();
        let legacy_evidence = evidence
            .iter()
            .copied()
            .map(|row| {
                let source = issues.get(&row.source_issue_id);
                AuditEvidenceEdge {
                    dependency_id: row.id,
                    source_issue_id: row.source_issue_id,
                    target_issue_id: row.target_issue_id,
                    source_owned: row.source_owned,
                    source_issue_number: source.map(|issue| issue.issue_number.clone()),
                    source_series_title: source
                        .and_then(|issue| titles.get(&issue.thread_id).cloned()),
                    source_status: source.map(|issue| issue.status.clone()),
                    origin: row.origin.clone(),
                    classification: row.classification.clone(),
                    provenance: row.provenance.clone(),
                    note: row.note.clone(),
                    evidence_class: evidence_class(row).to_string(),
                }
            })
            .collect();
        findings.push(FrontierAuditFinding {
            thread_id: frontier.thread_id,
            thread_title: titles
                .get(&frontier.thread_id)
                .cloned()
                .unwrap_or_else(|| format!("Thread {}", frontier.thread_id)),
            frontier_issue_id: frontier.issue_id,
            frontier_issue_number: frontier_issue.issue_number.clone(),
            frontier_status: frontier_issue.status.clone(),
            list_memberships,
            legacy_evidence,
            recommendation: RECOMMEND_MANUAL_REVIEW.to_string(),
        });
    }

    FrontierAuditReport {
        frontiers_examined: frontiers.len(),
        frontiers_protected: protected,
        unprotected_frontiers: gaps,
        findings,
        findings_omitted,
        actionable_reader_prerequisites: inputs.prerequisites.len(),
        inert_evidence_rows: legacy.len(),
        inert_evidence_counts: count_classes(legacy),
        unknown_provenance_prerequisites,
        unknown_provenance_fingerprint,
        note: AUDIT_NOTE.to_string(),
    }
}

fn count_classes(legacy: &[LegacyDependencyRow]) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for row in legacy {
        *counts.entry(evidence_class(row).to_string()).or_insert(0) += 1;
    }
    counts
}

#[cfg(test)]
mod tests;
