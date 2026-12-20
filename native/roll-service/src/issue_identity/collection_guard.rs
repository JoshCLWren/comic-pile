use super::*;

#[derive(Debug, Default)]
pub(super) struct CollectionGuardState {
    pub(super) volumes: std::collections::HashMap<(String, String), i32>,
    pub(super) threads: std::collections::HashMap<i32, i32>,
    pub(super) issues: std::collections::HashMap<i32, i32>,
    pub(super) issue_threads: std::collections::HashMap<i32, i32>,
    pub(super) identity_volumes: std::collections::HashMap<i32, std::collections::HashSet<(String, String)>>,
    pub(super) thread_identities: std::collections::HashMap<i32, std::collections::HashSet<(String, String)>>,
    pub(super) issue_volumes: std::collections::HashMap<i32, std::collections::HashSet<(String, String)>>,
    pub(super) series_threads: std::collections::HashMap<i32, std::collections::HashSet<i32>>,
    pub(super) issue_targets: std::collections::HashMap<i32, std::collections::HashSet<i32>>,
}

pub(super) fn guard_local_decision(
    state: &CollectionGuardState,
    fact: &serde_json::Map<String, JsonValue>,
) -> Option<(String, Vec<i32>)> {
    let resolved_issue_id = fact
        .get("resolved_issue_id")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32);
    let mut thread_id = fact
        .get("thread_id")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32);
    if let Some(issue_id) = resolved_issue_id {
        if let Some(ex_id) = state.issues.get(&issue_id) {
            return Some(("collection_issue_excluded".to_string(), vec![*ex_id]));
        }
        if let Some(tid) = state.issue_threads.get(&issue_id) {
            thread_id = Some(*tid);
        }
    }
    if let Some(tid) = thread_id {
        if let Some(ex_id) = state.threads.get(&tid) {
            return Some(("collection_thread_excluded".to_string(), vec![*ex_id]));
        }
    }
    if let Some(issue_identity_id) = fact
        .get("external_issue_identity_id")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32)
    {
        if let Some(targets) = state.issue_targets.get(&issue_identity_id) {
            for target in targets {
                if let Some(ex_id) = state.issues.get(target) {
                    return Some(("collection_issue_excluded".to_string(), vec![*ex_id]));
                }
                if let Some(tt) = state.issue_threads.get(target) {
                    if let Some(ex_id) = state.threads.get(tt) {
                        return Some(("collection_thread_excluded".to_string(), vec![*ex_id]));
                    }
                }
            }
        }
    }
    if let Some(series_identity_id) = fact
        .get("external_series_identity_id")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32)
    {
        if let Some(targets) = state.series_threads.get(&series_identity_id) {
            for target in targets {
                if let Some(ex_id) = state.threads.get(target) {
                    return Some(("collection_thread_excluded".to_string(), vec![*ex_id]));
                }
            }
        }
    }
    None
}

pub(super) fn guard_check(
    state: &CollectionGuardState,
    fact: &serde_json::Map<String, JsonValue>,
) -> Option<(String, Vec<i32>)> {
    if state.volumes.is_empty() && state.threads.is_empty() && state.issues.is_empty() {
        return None;
    }
    if let Some(local) = guard_local_decision(state, fact) {
        return Some(local);
    }
    let resolved_issue_id = fact
        .get("resolved_issue_id")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32);
    let thread_id = fact
        .get("thread_id")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32)
        .or_else(|| resolved_issue_id.and_then(|iid| state.issue_threads.get(&iid).copied()));
    let mut candidates: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();
    for key in ["external_series_identity_id", "external_issue_identity_id"] {
        if let Some(id) = fact.get(key).and_then(|v| v.as_i64()).map(|v| v as i32) {
            if let Some(vals) = state.identity_volumes.get(&id) {
                candidates.extend(vals.iter().cloned());
            }
        }
    }
    for key in ["comicvine_series_id", "volume_id"] {
        if let Some(v) = fact.get(key) {
            if let Some(s) = v.as_str() {
                candidates.insert(normalize_volume("comicvine", s));
            } else if let Some(n) = v.as_i64() {
                candidates.insert(normalize_volume("comicvine", &n.to_string()));
            }
        }
    }
    let provider = fact.get("series_provider").and_then(|v| v.as_str());
    let external_id = fact.get("series_external_id").and_then(|v| {
        v.as_str()
            .map(|s| s.to_string())
            .or_else(|| v.as_i64().map(|n| n.to_string()))
    });
    if let (Some(p), Some(eid)) = (provider, external_id.as_deref()) {
        candidates.insert(normalize_volume(p, eid));
    }
    if let Some(tid) = thread_id {
        if let Some(vals) = state.thread_identities.get(&tid) {
            candidates.extend(vals.iter().cloned());
        }
    }
    if let Some(iid) = resolved_issue_id {
        if let Some(vals) = state.issue_volumes.get(&iid) {
            candidates.extend(vals.iter().cloned());
        }
    }
    let mut matched: Vec<i32> = candidates
        .iter()
        .filter_map(|k| state.volumes.get(k).copied())
        .collect();
    matched.sort_unstable();
    matched.dedup();
    if !matched.is_empty() {
        return Some(("collection_volume_excluded".to_string(), matched));
    }
    if !state.volumes.is_empty() {
        let volume_providers: std::collections::HashSet<String> =
            state.volumes.keys().map(|(p, _)| p.clone()).collect();
        let candidate_providers: std::collections::HashSet<String> =
            candidates.iter().map(|(p, _)| p.clone()).collect();
        let missing_provider = volume_providers
            .difference(&candidate_providers)
            .next()
            .is_some();
        let malformed = candidates
            .iter()
            .any(|(p, v)| p == "comicvine" && !v.chars().all(|c| c.is_ascii_digit()));
        if candidates.is_empty() || candidates.len() > 1 || missing_provider || malformed {
            return Some((
                "collection_identity_requires_review".to_string(),
                Vec::new(),
            ));
        }
    }
    None
}

pub(super) fn add_metadata_volumes(
    provider: &str,
    metadata_text: Option<&str>,
    out: &mut std::collections::HashSet<(String, String)>,
) {
    let Some(mt) = metadata_text else {
        return;
    };
    let Ok(meta) = serde_json::from_str::<serde_json::Value>(mt) else {
        return;
    };
    if let Some(v) = meta.get("volume_id") {
        if let Some(s) = v.as_str() {
            out.insert(normalize_volume(provider, s));
        } else if let Some(n) = v.as_i64() {
            out.insert(normalize_volume(provider, &n.to_string()));
        }
    }
    if let Some(vol) = meta.get("volume").and_then(|v| v.as_object()) {
        if let Some(v) = vol.get("id") {
            if let Some(s) = v.as_str() {
                out.insert(normalize_volume(provider, s));
            } else if let Some(n) = v.as_i64() {
                out.insert(normalize_volume(provider, &n.to_string()));
            }
        }
    }
}
