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
    option_inputs::{LegacyDependencyEvidence, LegacyDependencyRow, OptionInputs},
    reading_constraints::ValidatedReadingInputs,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Fixed recommendation carried by every finding: a human decides, not Roll.
pub const RECOMMEND_MANUAL_REVIEW: &str = "manual_review";

/// Report-only disclaimer. Converted rows stay inert (#2366, #3676); unknown-historical
/// prerequisites stay enforced without fabricated reader origins.
pub const AUDIT_NOTE: &str = "Read-only evidence for manual review. Findings never block, \
promote or author prerequisites, and no blanket promotion of converted rows is suggested; \
reader-authored and unknown-historical prerequisites have execution authority, while converted \
rows remain inert (#2366, #3676, #5993). Review each finding against present reader intent \
before any owner-approved data repair.";

/// Upper bound on findings in one response. This and every other 40-entry
/// report budget below are the one canonical reported-ids budget from
/// `reading_constraints::recovery_bounds`, re-exported here so they cannot
/// drift from the graph-response caps.
pub const MAX_REPORTED_FINDINGS: usize = crate::reading_constraints::MAX_REPORTED_IDS;

/// Upper bound on unknown-provenance prerequisites reported (and
/// fingerprinted) in one response. Collection stops at this cap before
/// mapping the remaining rows.
pub(crate) const MAX_UNKNOWN_PROVENANCE_REPORTED: usize =
    crate::reading_constraints::MAX_REPORTED_IDS;

/// Upper bound on legacy evidence edges collected into one finding.
/// Indexing stops collecting per target at this cap, before any row is
/// mapped into an evidence edge.
pub(crate) const MAX_EVIDENCE_PER_FINDING: usize = crate::reading_constraints::MAX_REPORTED_IDS;

/// Upper bound on list memberships mapped into one finding.
const MAX_MEMBERSHIPS_PER_FINDING: usize = crate::reading_constraints::MAX_REPORTED_IDS;

/// Total legacy-evidence rows one diagnostics fetch/audit may examine:
/// enough to fill every reported finding at its per-finding evidence cap
/// (40 x 40 = 1600), and no more. The SQL fetch `LIMIT`s to this value
/// before materializing any row, and indexing/counting in this module
/// stop examining rows at the same cap, so a larger stored evidence set
/// costs one bounded pass regardless of its size.
pub(crate) const MAX_LEGACY_EVIDENCE_ROWS: usize =
    MAX_REPORTED_FINDINGS.saturating_mul(MAX_EVIDENCE_PER_FINDING);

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
    /// Bounded at [`MAX_LEGACY_EVIDENCE_ROWS`]; see `inert_evidence_omitted`.
    pub inert_evidence_rows: usize,
    /// True when the stored evidence set exceeded the examined budget and
    /// rows were omitted from this report.
    pub inert_evidence_truncated: bool,
    /// Stored inert rows beyond the examined budget
    /// (`total - inert_evidence_rows`, saturating).
    pub inert_evidence_omitted: usize,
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
/// [`MAX_EVIDENCE_PER_FINDING`] rows per target and examining at most
/// [`MAX_LEGACY_EVIDENCE_ROWS`] rows in total. Both caps are enforced
/// here, before any row is mapped into an evidence edge, so an oversized
/// evidence set costs one bounded pass instead of a full scan per
/// frontier plus unbounded mapping or an unbounded target-key map.
/// Returns the index and how many rows were examined before stopping.
fn index_legacy_evidence(
    legacy: &[LegacyDependencyRow],
) -> (BTreeMap<i32, Vec<&LegacyDependencyRow>>, usize) {
    let mut by_target: BTreeMap<i32, Vec<&LegacyDependencyRow>> = BTreeMap::new();
    let mut examined = 0usize;
    for row in legacy {
        if examined >= MAX_LEGACY_EVIDENCE_ROWS {
            break;
        }
        examined = examined.saturating_add(1);
        let evidence = by_target.entry(row.target_issue_id).or_default();
        if evidence.len() < MAX_EVIDENCE_PER_FINDING {
            evidence.push(row);
        }
    }
    (by_target, examined)
}

/// Index list memberships only for candidate frontier issues, in one
/// bounded pass over list entries. The previous per-finding
/// `list.entries.iter().find(...)` rescanned every entry of every list for
/// every finding (worst case the full entry lists times the findings).
/// Here entries are examined once, examinations stop at the canonical
/// snapshot-entries budget, and per-issue memberships stop at
/// [`MAX_MEMBERSHIPS_PER_FINDING`]; membership lookup per finding is then
/// O(1) against this index. Returns the index and examinations made.
fn index_list_memberships(
    inputs: &OptionInputs,
    candidate_issue_ids: &HashSet<i32>,
) -> (HashMap<i32, Vec<AuditListMembership>>, usize) {
    let mut by_issue: HashMap<i32, Vec<AuditListMembership>> =
        HashMap::with_capacity(candidate_issue_ids.len().min(MAX_REPORTED_FINDINGS));
    let mut examined = 0usize;
    'lists: for list in &inputs.lists {
        for entry in &list.entries {
            if examined >= crate::reading_constraints::MAX_SNAPSHOT_ENTRIES {
                break 'lists;
            }
            examined = examined.saturating_add(1);
            if !candidate_issue_ids.contains(&entry.issue_id) {
                continue;
            }
            let memberships = by_issue.entry(entry.issue_id).or_default();
            if memberships.len() < MAX_MEMBERSHIPS_PER_FINDING {
                memberships.push(AuditListMembership {
                    list_id: list.list_id,
                    list_name: list.name.clone(),
                    mode: list.mode.clone(),
                    gate: entry.gate.clone(),
                    skipped: entry.skipped,
                });
            }
        }
    }
    (by_issue, examined)
}

/// Bounded title/issue lookups: materialize maps only for the issue/thread
/// ids the capped findings actually need (frontier ids plus evidence
/// source ids), instead of cloning a map of every owned thread and issue
/// before the 40-finding cap applies. The scans stop at the canonical
/// snapshot issue/thread budgets combined; returns maps and the number of
/// rows examined before stopping.
fn bounded_lookups<'a>(
    inputs: &'a OptionInputs,
    needed_issue_ids: &HashSet<i32>,
    needed_thread_ids: &HashSet<i32>,
) -> (
    BTreeMap<i32, String>,
    BTreeMap<i32, &'a crate::reading_inputs::ReadingIssue>,
    usize,
) {
    let scan_cap = crate::reading_constraints::MAX_SNAPSHOT_ISSUES
        .saturating_add(crate::reading_constraints::MAX_SNAPSHOT_THREADS);
    let mut examined = 0usize;
    let mut issues: BTreeMap<i32, &crate::reading_inputs::ReadingIssue> = BTreeMap::new();
    let mut thread_ids: HashSet<i32> = needed_thread_ids.clone();
    for issue in &inputs.core.issues {
        if examined >= scan_cap {
            break;
        }
        examined = examined.saturating_add(1);
        if needed_issue_ids.contains(&issue.id) {
            thread_ids.insert(issue.thread_id);
            issues.insert(issue.id, issue);
        }
    }
    let mut titles: BTreeMap<i32, String> = BTreeMap::new();
    for thread in &inputs.core.threads {
        if examined >= scan_cap {
            break;
        }
        examined = examined.saturating_add(1);
        if thread_ids.contains(&thread.id) {
            titles.insert(thread.id, thread.title.clone());
        }
    }
    (titles, issues, examined)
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
    legacy: &LegacyDependencyEvidence,
) -> FrontierAuditReport {
    let (unknown_provenance_prerequisites, _unknown_examined) =
        unknown_provenance_prerequisites(inputs);
    let unknown_provenance_fingerprint =
        unknown_provenance_fingerprint(&unknown_provenance_prerequisites);
    // Bound evidence work before any mapping: indexing and counting stop
    // at [`MAX_LEGACY_EVIDENCE_ROWS`] examined rows, and the report names
    // the omitted remainder from the loader's DB-side total.
    let (evidence_by_target, inert_evidence_rows) = index_legacy_evidence(&legacy.rows);
    let evidence_total = legacy.total_rows.max(legacy.rows.len());
    let inert_evidence_omitted = evidence_total.saturating_sub(inert_evidence_rows);
    let inert_evidence_truncated = legacy.truncated || inert_evidence_omitted > 0;
    let inert_evidence_counts = count_classes(&legacy.rows);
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
            inert_evidence_rows,
            inert_evidence_truncated,
            inert_evidence_omitted,
            inert_evidence_counts,
            unknown_provenance_prerequisites,
            unknown_provenance_fingerprint,
            note: AUDIT_NOTE.to_string(),
        };
    };

    // Upstream bounds for the capped findings: candidate frontiers are the
    // first [`MAX_REPORTED_FINDINGS`] unprotected frontiers with evidence
    // (the same gap condition the counting loop below applies), and only
    // their issue/thread ids plus evidence-source ids are materialized.
    let mut candidate_issue_ids: HashSet<i32> = HashSet::new();
    let mut needed_issue_ids: HashSet<i32> = HashSet::new();
    let mut needed_thread_ids: HashSet<i32> = HashSet::new();
    for frontier in &frontiers {
        if candidate_issue_ids.len() >= MAX_REPORTED_FINDINGS {
            break;
        }
        if !frontier.unsatisfied.is_empty() {
            continue;
        }
        let Some(evidence) = evidence_by_target
            .get(&frontier.issue_id)
            .filter(|rows| !rows.is_empty())
        else {
            continue;
        };
        candidate_issue_ids.insert(frontier.issue_id);
        needed_issue_ids.insert(frontier.issue_id);
        needed_thread_ids.insert(frontier.thread_id);
        for row in evidence.iter().take(MAX_EVIDENCE_PER_FINDING) {
            needed_issue_ids.insert(row.source_issue_id);
        }
    }
    let (memberships_by_issue, _memberships_examined) =
        index_list_memberships(inputs, &candidate_issue_ids);
    let (titles, issues, _lookup_examined) =
        bounded_lookups(inputs, &needed_issue_ids, &needed_thread_ids);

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
        // Findings past the reporting cap are counted, never built: past
        // this point the loop only counts protected/gap frontiers. The
        // bounded lookups intentionally hold only the capped candidates'
        // issues, so this check must precede the lookup.
        if findings.len() >= MAX_REPORTED_FINDINGS {
            findings_omitted += 1;
            continue;
        }
        let Some(frontier_issue) = issues.get(&frontier.issue_id) else {
            continue;
        };
        // O(1) index lookup: the bounded index above already stopped at
        // the per-finding membership cap during its single pass.
        let list_memberships = memberships_by_issue
            .get(&frontier.issue_id)
            .cloned()
            .unwrap_or_default();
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
        inert_evidence_rows,
        inert_evidence_truncated,
        inert_evidence_omitted,
        inert_evidence_counts,
        unknown_provenance_prerequisites,
        unknown_provenance_fingerprint,
        note: AUDIT_NOTE.to_string(),
    }
}

fn count_classes(legacy: &[LegacyDependencyRow]) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut examined = 0usize;
    for row in legacy {
        if examined >= MAX_LEGACY_EVIDENCE_ROWS {
            break;
        }
        examined = examined.saturating_add(1);
        *counts.entry(evidence_class(row).to_string()).or_insert(0) += 1;
    }
    counts
}

#[cfg(test)]
mod index_tests;
#[cfg(test)]
mod tests;
