//! Shared read-path parsing for ComicVine creator credits.
//!
//! Stored issue metadata has two shapes in production: the normalized
//! `creator_credits` array emitted by the provider/catalog paths, and the
//! provider-shaped `person_credits` array (top-level on legacy rows or under
//! `raw_provider_payload`). Some rows carry an empty canonical array beside
//! populated provider-shaped arrays, so every read path resolves the first
//! usable source in canonical-precedence order: `creator_credits`, then
//! top-level `person_credits`, then `raw_provider_payload.person_credits`.
//!
//! Roles are normalized through the same role helper as manual credits
//! (trim/lowercase whitespace, `cover artist` → `cover`, `penciller` →
//! `penciler`), comma-separated role strings and role arrays are both split,
//! and duplicate `(id, roles)` pairs are dropped. Malformed entries are
//! skipped rather than fabricated; no source name is turned into a provider
//! id. This module only parses metadata already stored in the database.

use super::{normalize_manual_role, CreatorCredit};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};

/// SQL that parses one ComicVine identity's metadata once, as `meta.ej`
/// (#7579). It runs per row of a reader-scoped `r` relation with an
/// `external_identity_id` column, so credits are read only for the reader's
/// own identities. `OFFSET 0` keeps the planner from inlining the subquery,
/// which would re-run the `json` to `jsonb` cast for every reference below.
pub(crate) const CV_METADATA_FOR_IDENTITY: &str = r#"CROSS JOIN LATERAL (
            SELECT e.metadata_json::jsonb AS ej FROM external_identities e
            WHERE e.id = r.external_identity_id AND e.provider = 'comicvine'
            OFFSET 0) meta"#;

/// SQL jsonb expression that expands every supported creator-credit source
/// of `meta.ej` (see [`CV_METADATA_FOR_IDENTITY`]).
/// Used only for SQL-side candidate/coverage predicates; the Rust parser above
/// still applies canonical precedence and role normalization to the chosen
/// source. Concatenating all arrays keeps the predicate from missing a legacy
/// row while never affecting which source the parser reads.
pub(crate) const CV_CREDIT_ARRAYS: &str = r#"(CASE
        WHEN jsonb_typeof(meta.ej->'creator_credits') = 'array'
            THEN meta.ej->'creator_credits' ELSE '[]'::jsonb END
     || CASE
        WHEN jsonb_typeof(meta.ej->'person_credits') = 'array'
            THEN meta.ej->'person_credits' ELSE '[]'::jsonb END
     || CASE
        WHEN jsonb_typeof(meta.ej->'raw_provider_payload'->'person_credits') = 'array'
            THEN meta.ej->'raw_provider_payload'->'person_credits' ELSE '[]'::jsonb END)"#;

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

/// Read the three creator-credit sources projected by [`CREDIT_SOURCE_COLUMNS`]
/// from a database row.
pub(crate) fn extract_credits_from_row(
    row: &tokio_postgres::Row,
    purpose: CreditPurpose,
) -> Result<Vec<CreatorCredit>, tokio_postgres::Error> {
    let canonical: Option<String> = row.try_get(1)?;
    let legacy: Option<String> = row.try_get(2)?;
    let raw_provider: Option<String> = row.try_get(3)?;
    Ok(extract_credits(
        canonical.as_deref(),
        legacy.as_deref(),
        raw_provider.as_deref(),
        purpose,
    ))
}

/// SQL projection for the three creator-credit sources read in order (row
/// columns 1..=3) by [`extract_credits_from_row`].
pub(crate) const CREDIT_SOURCE_COLUMNS: &str = "e.metadata_json->>'creator_credits', \
    e.metadata_json->>'person_credits', \
    e.metadata_json#>>'{raw_provider_payload,person_credits}'";

#[cfg(test)]
mod tests {
    use super::*;

    fn ids_and_roles(credits: &[CreatorCredit]) -> Vec<(i64, String)> {
        credits
            .iter()
            .map(|credit| (credit.external_id, credit.roles.join(",")))
            .collect()
    }

    #[test]
    fn canonical_credits_parse_roles_ids_and_duplicates() {
        let canonical = serde_json::json!([
            {"id": 3267, "name": "Mark Texeira", "role": "penciller, inker, Cover Artist"},
            {"id": "3267", "name": "Mark Texeira", "role": "penciler,inker,cover"},
            {"id": 12272, "name": "  Larry Hama  ", "role": ["writer", "writer"]},
            {"id": 25538, "name": "Marie Javins", "role": ""},
            {"id": 40985, "name": "Bob Harras"},
            {"name": "No Stable Id", "role": "writer"},
            {"id": 7, "name": "   ", "role": "writer"},
            {"id": "not-a-number", "name": "Bad Id", "role": "writer"},
            "not-an-object",
            null
        ])
        .to_string();
        let legacy = serde_json::json!([
            {"id": 999, "name": "Loser", "role": "writer"}
        ])
        .to_string();
        let credits = extract_credits(
            Some(&canonical),
            Some(&legacy),
            None,
            CreditPurpose::Analytics,
        );
        assert_eq!(
            ids_and_roles(&credits),
            vec![
                (3267, "cover,inker,penciler".to_string()),
                (12272, "writer".to_string()),
                (25538, String::new()),
                (40985, String::new()),
            ]
        );
        assert_eq!(credits[0].display_name, "Mark Texeira");
        assert_eq!(credits[1].display_name, "Larry Hama");
    }

    #[test]
    fn canonical_precedence_prevents_mixing_equivalent_sources() {
        let canonical = serde_json::json!([
            {"id": 1, "name": "Canonical", "role": "writer"}
        ])
        .to_string();
        let legacy = serde_json::json!([
            {"id": 1, "name": "Canonical", "role": "writer"},
            {"id": 2, "name": "Legacy Only", "role": "penciler"}
        ])
        .to_string();
        let raw = serde_json::json!([
            {"id": 3, "name": "Raw Only", "role": "inker"}
        ])
        .to_string();
        let credits = extract_credits(
            Some(&canonical),
            Some(&legacy),
            Some(&raw),
            CreditPurpose::Analytics,
        );
        assert_eq!(ids_and_roles(&credits), vec![(1, "writer".to_string())]);
    }

    #[test]
    fn empty_or_unusable_canonical_falls_back_to_legacy_then_raw() {
        let legacy = serde_json::json!([
            {"id": 12272, "name": "Larry Hama", "role": "writer"}
        ])
        .to_string();
        let raw = serde_json::json!([
            {"id": 25538, "name": "Marie Javins", "role": "colorist"}
        ])
        .to_string();

        for canonical in [
            None,
            Some("null"),
            Some("[]"),
            Some("{}"),
            Some("not json"),
            Some("[{\"role\":\"writer\"}]"),
            Some("[{\"id\":1,\"name\":\"   \"}]"),
        ] {
            assert_eq!(
                ids_and_roles(&extract_credits(
                    canonical,
                    Some(&legacy),
                    Some(&raw),
                    CreditPurpose::Analytics
                )),
                vec![(12272, "writer".to_string())],
                "canonical {canonical:?}"
            );
        }

        for legacy in [
            None,
            Some("null"),
            Some("[]"),
            Some("{}"),
            Some("[\"bad\"]"),
        ] {
            assert_eq!(
                ids_and_roles(&extract_credits(
                    Some("[]"),
                    legacy,
                    Some(&raw),
                    CreditPurpose::Analytics
                )),
                vec![(25538, "colorist".to_string())],
                "legacy {legacy:?}"
            );
        }
        assert!(extract_credits(None, None, None, CreditPurpose::Analytics).is_empty());
        assert!(
            extract_credits(Some("[]"), Some("[]"), Some("[]"), CreditPurpose::Analytics)
                .is_empty()
        );
    }
    #[test]
    fn affinity_uses_first_source_with_roles_but_analytics_keeps_roleless_credits() {
        let roleless = r#"[{"id":1,"name":"Canonical"}]"#;
        let mixed = r#"[{"id":1,"name":"Canonical"},{"id":2,"name":"Writer","role":"writer"}]"#;
        let legacy = r#"[{"id":3,"name":"Legacy","role":"penciller"}]"#;
        let raw = r#"[{"id":4,"name":"Raw","role":"inker"}]"#;
        for (canonical, fallback, purpose, id, role) in [
            (roleless, legacy, CreditPurpose::Analytics, 1, ""),
            (roleless, legacy, CreditPurpose::Affinity, 3, "penciler"),
            (mixed, legacy, CreditPurpose::Affinity, 2, "writer"),
            (roleless, roleless, CreditPurpose::Affinity, 4, "inker"),
        ] {
            let credits = extract_credits(Some(canonical), Some(fallback), Some(raw), purpose);
            assert_eq!(ids_and_roles(&credits), vec![(id, role.to_string())]);
        }
    }
}
