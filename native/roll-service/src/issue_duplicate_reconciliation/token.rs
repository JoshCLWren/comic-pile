//! Preview token binding a duplicate reconciliation preview to the state it
//! reviewed. Any change to the issues or the reviewed decisions invalidates the
//! token so an apply cannot silently reuse a stale preview.

use super::DuplicateIssueEvidence;
use std::collections::HashMap;

pub(super) fn compute_preview_token(
    user_id: i32,
    canonical_issue_id: i32,
    duplicate_issue_ids: &[i32],
    canonical: &DuplicateIssueEvidence,
    duplicates: &[DuplicateIssueEvidence],
    decisions: &HashMap<String, String>,
) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(user_id.to_le_bytes());
    hasher.update(canonical_issue_id.to_le_bytes());
    for id in duplicate_issue_ids {
        hasher.update(id.to_le_bytes());
    }
    // capture state: statuses, read_ats, event counts, mapping ids
    hasher.update(canonical.status.as_bytes());
    if let Some(ra) = &canonical.read_at {
        hasher.update(ra.as_bytes());
    }
    hasher.update((canonical.rating_events.len() as i32).to_le_bytes());
    hasher.update((canonical.read_events.len() as i32).to_le_bytes());
    if let Some(cv) = &canonical.comicvine_issue_id {
        hasher.update(cv.as_bytes());
    }
    for d in duplicates {
        hasher.update(d.status.as_bytes());
        if let Some(ra) = &d.read_at {
            hasher.update(ra.as_bytes());
        }
        hasher.update((d.rating_events.len() as i32).to_le_bytes());
        hasher.update((d.read_events.len() as i32).to_le_bytes());
        if let Some(cv) = &d.comicvine_issue_id {
            hasher.update(cv.as_bytes());
        }
        hasher.update((d.list_memberships.len() as i32).to_le_bytes());
    }
    // Decisions are part of the reviewed contract: changing link vs keep-distinct
    // invalidates the token so an apply cannot silently reuse a stale preview.
    let mut decision_keys: Vec<(&String, &String)> = decisions.iter().collect();
    decision_keys.sort_by(|a, b| a.0.cmp(b.0));
    for (key, value) in decision_keys {
        hasher.update(key.as_bytes());
        hasher.update(value.as_bytes());
    }
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}
