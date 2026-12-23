/// Typed ComicVine credits shared by creator analytics and affinity.

use super::{normalize_manual_role, CreatorCredit};
use std::collections::BTreeSet;

/// Join from a reader-scoped relation `r` with an `external_identity_id`
/// column to the typed ComicVine creator credits (#7579).
/// `comicvine_issue_entities` holds one row per creator role, filled at
/// import by #7577, so the SQL-side candidate/coverage predicates match
/// credits without parsing any provider JSON. `ce` is exposed for a caller
/// that filters on the creator id.
pub(crate) const CV_PERSON_CREDITS: &str = r#"JOIN comicvine_issue_entities ce
        ON ce.issue_external_identity_id = m.external_identity_id
       AND ce.kind = 'person'"#;

/// Elect the semantic identity before joining credits: an elected issue
/// without credits must not inherit a secondary mapping's characters.
pub(super) const READER_CREDITS: &str = "WITH reader_identities AS MATERIALIZED (
    SELECT i.id::bigint AS issue_id, m.external_identity_id,
           e.id = MIN(e.id) FILTER (WHERE e.entity_type = 'issue')
               OVER (PARTITION BY i.id) AS elected
    FROM threads t JOIN issues i ON i.thread_id = t.id
    JOIN issue_external_identity_mappings m ON m.issue_id = i.id
    JOIN external_identities e ON e.id = m.external_identity_id
    WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
      AND m.status = 'confirmed' AND e.provider = 'comicvine'
      AND ($2::bigint[] IS NULL OR i.id = ANY($2::bigint[])))
    SELECT r.issue_id, ce.kind::text, ce.comicvine_id, entity.name,
           array_remove(array_agg(ce.role), NULL) AS roles
    FROM reader_identities r
    JOIN comicvine_issue_entities ce ON ce.issue_external_identity_id = m.external_identity_id
    JOIN comicvine_entities entity USING (kind, comicvine_id)
    WHERE ce.kind = 'person' OR ($3 AND r.elected AND ce.kind IN ('character','team','story_arc'))
    GROUP BY r.issue_id, ce.kind, ce.comicvine_id, entity.name
    ORDER BY r.issue_id, ce.kind, ce.comicvine_id";

/// Rows come from `comicvine_normalize`, which keeps only numeric ComicVine
/// ids and non-blank names; roles are normalized and deduplicated here.
/// Whether a credit with no role counts stays a caller policy: analytics
/// keeps it (as the retired `Analytics` parser did) and affinity drops it.
pub(super) fn person(row: &tokio_postgres::Row) -> CreatorCredit {
    // `array_remove(array_agg(ce.role), NULL)` yields no elements when the
    // credit has no role; decode defensively so a NULL aggregate can never
    // panic this load.
    let roles: Vec<String> = row
        .get::<_, Option<Vec<String>>>("roles")
        .unwrap_or_default();
    CreatorCredit {
        external_id: row.get("comicvine_id"),
        display_name: row.get("name"),
        roles: roles.iter().filter_map(|role| normalize_manual_role(role))
            .collect::<BTreeSet<_>>().into_iter().collect(),
    }
}

// Reference parser for the pre-normalization credit contract.
#[cfg(test)]
mod legacy {
use super::*;
use serde_json::Value;
use std::collections::HashSet;

fn coerce_creator_id(value: &Value) -> Option<i64> {
    if let Some(i) = value.as_i64() {
        return Some(i);
    }
    if let Some(u) = value.as_u64() {
        return Some(u as i64);
    }
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))?
        .parse()
        .ok()
}

fn extract_roles(value: Option<&Value>) -> Vec<String> {
    let mut roles: BTreeSet<String> = BTreeSet::new();
    let mut push = |role: &str| {
        for part in role.split(',') {
            if let Some(normalized) = normalize_manual_role(part) {
                roles.insert(normalized);
            }
        }
    };
    match value {
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(text) = item.as_str() {
                    push(text);
                }
            }
        }
        Some(Value::String(text)) => push(text),
        _ => {}
    }
    roles.into_iter().collect()
}

fn extract_credit_source(raw: Option<&str>) -> Vec<CreatorCredit> {
    let Some(text) = raw else {
        return vec![];
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text) else {
        return vec![];
    };
    let mut out: Vec<CreatorCredit> = Vec::new();
    let mut seen: HashSet<(i64, Vec<String>)> = HashSet::new();
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(external_id) = obj.get("id").and_then(coerce_creator_id) else {
            continue;
        };
        let Some(name) = obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let roles = extract_roles(obj.get("role"));
        if seen.insert((external_id, roles.clone())) {
            out.push(CreatorCredit {
                external_id,
                roles,
                display_name: name.to_string(),
            });
        }
    }
    out.sort_by(|a, b| {
        a.external_id
            .cmp(&b.external_id)
            .then(a.roles.cmp(&b.roles))
    });
    out
}

/// Analytics can display names without roles; affinity needs a role feature
/// before a source can take precedence over lower-priority metadata.
#[derive(Clone, Copy)]
pub(crate) enum CreditPurpose {
    Analytics,
    Affinity,
}

/// Resolve canonical creator credits with fallback to legacy/provider-shaped
/// `person_credits` only when the higher-precedence source yields no usable
/// credit. Equivalent sources are never merged (so duplicates cannot double a
/// vote), and every entry keeps its stable provider id and normalized roles.
pub(crate) fn extract_credits(
    canonical: Option<&str>,
    legacy: Option<&str>,
    raw_provider: Option<&str>,
    purpose: CreditPurpose,
) -> Vec<CreatorCredit> {
    for source in [canonical, legacy, raw_provider] {
        let mut parsed = extract_credit_source(source);
        if matches!(purpose, CreditPurpose::Affinity) {
            parsed.retain(|credit| !credit.roles.is_empty());
        }
        if !parsed.is_empty() {
            return parsed;
        }
    }
    vec![]
}