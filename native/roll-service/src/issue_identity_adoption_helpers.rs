//! Adoption-commit request helpers (#6290): decision normalization,
//! idempotent plan naming, and request fingerprinting for replay
//! receipts. Extracted from `issue_identity` so the shared-definition
//! linking in the commit path does not grow that module further.

use crate::issue_identity::{sha256_hex, CblAdoptionCommitRequest};

pub(crate) fn normalize_decisions(
    req: &CblAdoptionCommitRequest,
) -> (
    std::collections::HashMap<i32, String>,
    std::collections::HashMap<String, String>,
    std::collections::HashMap<i32, String>,
) {
    let mut series = std::collections::HashMap::new();
    for s in &req.series_decisions {
        series.insert(s.series_name.clone(), s.decision.clone());
    }
    let mut overrides = std::collections::HashMap::new();
    for o in &req.series_overrides {
        overrides.insert(o.cbl_position, o.decision.clone());
    }
    (req.entry_decisions.clone(), series, overrides)
}

/// Pick a Reading Plan name that cannot collide with one the reader already
/// owns.
///
/// Untargeted CBL adoption creates a brand-new plan. When the source name was
/// already in use, emitting a second indistinguishable plan (or letting a
/// caller treat the existing one as the implicit target) is what destroyed a
/// curated plan in #3933. Return the source name when it is free; otherwise
/// append ` (2)`, ` (3)`, ... until the name is distinct for this reader.
pub(crate) fn unique_adoption_plan_name(
    base_name: &str,
    existing_names: &std::collections::HashSet<String>,
) -> String {
    if !existing_names.contains(base_name) {
        return base_name.to_string();
    }
    for suffix in 2..u32::MAX {
        let candidate = format!("{base_name} ({suffix})");
        if !existing_names.contains(&candidate) {
            return candidate;
        }
    }
    // Unreachable in practice: the candidate space grows with the plan count.
    format!("{base_name} (dedupe exhausted)")
}

pub(crate) fn cbl_adoption_request_fingerprint(
    list_id: i32,
    target_plan_id: Option<i32>,
    request: &CblAdoptionCommitRequest,
) -> String {
    let mut entry_decisions: Vec<(i32, &str)> = request
        .entry_decisions
        .iter()
        .map(|(k, v)| (*k, v.as_str()))
        .collect();
    entry_decisions.sort_by_key(|(k, _)| *k);
    let mut series_decisions: Vec<(&str, &str)> = request
        .series_decisions
        .iter()
        .map(|s| (s.series_name.as_str(), s.decision.as_str()))
        .collect();
    series_decisions.sort_by(|a, b| a.0.cmp(b.0).then(a.1.cmp(b.1)));
    let mut series_overrides: Vec<(i32, &str)> = request
        .series_overrides
        .iter()
        .map(|s| (s.cbl_position, s.decision.as_str()))
        .collect();
    series_overrides.sort_by_key(|(k, _)| *k);
    let payload = serde_json::json!({
        "list_id": list_id,
        "target_plan_id": target_plan_id,
        "content_hash": request.content_hash,
        "revision_sha": request.revision_sha,
        "entry_decisions": entry_decisions,
        "series_decisions": series_decisions,
        "series_overrides": series_overrides,
        "idempotency_key": request.idempotency_key.as_deref(),
        // A version guard or a newly approved overlap decision is part of the
        // committed intent: replaying an older receipt would skip both.
        "list_version": request.list_version,
        "overlap_decisions": request.overlap_decisions,
    });
    let serialized = serde_json::to_vec(&payload).unwrap_or_default();
    sha256_hex(&serialized)
}
