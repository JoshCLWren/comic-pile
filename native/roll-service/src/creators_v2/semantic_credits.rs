//! Shared read-path parsing for ComicVine semantic credits: characters,
//! teams, and story arcs (#7168).
//!
//! Stored issue metadata (on the confirmed ComicVine `external_identities`
//! row) carries these entities in two shapes: the canonical `characters` /
//! `teams` / `story_arcs` arrays emitted by the provider/catalog paths, and
//! the provider-shaped `character_credits` / `team_credits` /
//! `story_arc_credits` arrays on legacy rows or under
//! `raw_provider_payload`. Some rows carry an empty canonical array beside
//! populated provider-shaped arrays, so every read path reconciles all
//! sources in canonical-precedence order (`characters`, then
//! `character_credits`, then the raw-provider-payload counterparts): the
//! first usable occurrence of a stable provider id wins its display label
//! and source provenance, and the same entity from two source arrays votes
//! once per issue. Malformed entries are skipped rather than fabricated; a
//! name alone never becomes a provider id. This module only parses metadata
//! already stored in the database; it never mutates rows.

use crate::affinity::AffinityFeature;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// One semantic entity kind parsed from stored provider metadata. The
/// namespace is the affinity core identity dimension for the kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum SemanticKind {
    Character,
    Team,
    StoryArc,
}

impl SemanticKind {
    pub(crate) fn namespace(&self) -> &'static str {
        match self {
            SemanticKind::Character => "character",
            SemanticKind::Team => "team",
            SemanticKind::StoryArc => "story_arc",
        }
    }

    /// Provenance names of the four metadata sources carrying this kind,
    /// in canonical-precedence order: canonical array, provider-shaped
    /// array, then the same two under `raw_provider_payload`. The SQL
    /// projection ([`SEMANTIC_SOURCE_COLUMNS`]) reads them in this order.
    fn source_names(&self) -> [&'static str; 4] {
        match self {
            SemanticKind::Character => [
                "characters",
                "character_credits",
                "raw_provider_payload.characters",
                "raw_provider_payload.character_credits",
            ],
            SemanticKind::Team => [
                "teams",
                "team_credits",
                "raw_provider_payload.teams",
                "raw_provider_payload.team_credits",
            ],
            SemanticKind::StoryArc => [
                "story_arcs",
                "story_arc_credits",
                "raw_provider_payload.story_arcs",
                "raw_provider_payload.story_arc_credits",
            ],
        }
    }
}

/// One parsed semantic credit: a stable provider id, its display label, and
/// the metadata key it was read from (its provenance). Alternate observed
/// labels for the same kind and provider id are kept as identity evidence
/// for tag proof, not as additional features.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SemanticCredit {
    pub kind: SemanticKind,
    pub external_id: i64,
    pub display_name: String,
    pub source: &'static str,
    /// Other observed labels for this exact kind and provider ID, for tag
    /// proof only. Never votes as a separate feature.
    pub aliases: BTreeSet<String>,
}

impl SemanticCredit {
    /// Map to one typed affinity feature in the kind's namespace.
    pub(crate) fn to_feature(&self) -> AffinityFeature {
        AffinityFeature::new(
            self.kind.namespace(),
            self.external_id.to_string(),
            self.display_name.clone(),
            self.source,
        )
    }
}

/// SQL projection for every semantic source, in the fixed kind/source order
/// [`extract_semantic_from_row`] reads: for each kind (character, team,
/// story arc) the canonical key, the provider-shaped key, then both under
/// `raw_provider_payload`. Twelve optional text columns.
pub(crate) const SEMANTIC_SOURCE_COLUMNS: &str = "e.metadata_json->>'characters', \
    e.metadata_json->>'character_credits', \
    e.metadata_json#>>'{raw_provider_payload,characters}', \
    e.metadata_json#>>'{raw_provider_payload,character_credits}', \
    e.metadata_json->>'teams', \
    e.metadata_json->>'team_credits', \
    e.metadata_json#>>'{raw_provider_payload,teams}', \
    e.metadata_json#>>'{raw_provider_payload,team_credits}', \
    e.metadata_json->>'story_arcs', \
    e.metadata_json->>'story_arc_credits', \
    e.metadata_json#>>'{raw_provider_payload,story_arcs}', \
    e.metadata_json#>>'{raw_provider_payload,story_arc_credits}'";

fn coerce_provider_id(value: &Value) -> Option<i64> {
    let id = match value {
        Value::Number(number) => number.as_i64()?,
        Value::String(text) if text.bytes().all(|byte| byte.is_ascii_digit()) => {
            text.parse::<i64>().ok()?
        }
        _ => return None,
    };
    (id > 0).then_some(id)
}

fn parse_source(
    kind: SemanticKind,
    source: &'static str,
    raw: Option<&str>,
    credits: &mut BTreeMap<(SemanticKind, i64), SemanticCredit>,
) {
    let Some(text) = raw else {
        return;
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text) else {
        return;
    };
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(external_id) = obj.get("id").and_then(coerce_provider_id) else {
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
        let credit = credits
            .entry((kind, external_id))
            .or_insert_with(|| SemanticCredit {
                kind,
                external_id,
                display_name: name.to_string(),
                source,
                aliases: BTreeSet::new(),
            });
        if name != credit.display_name.as_str() {
            credit.aliases.insert(name.to_string());
        }
    }
}

/// Reconcile `(kind, source, raw-array-text)` triples in precedence order:
/// the first usable occurrence of each stable id wins, so one provider
/// entity appears once per kind per issue. Alternate names observed beside
/// the same id are kept as identity evidence (`aliases`), not as extra
/// features. Output is sorted by `(kind, external_id)` for determinism.
pub(crate) fn extract_semantic_credits(
    sources: &[(SemanticKind, &'static str, Option<&str>)],
) -> Vec<SemanticCredit> {
    let mut credits = BTreeMap::new();
    for &(kind, source, raw) in sources {
        parse_source(kind, source, raw, &mut credits);
    }
    credits.into_values().collect()
}

/// Read the twelve semantic source columns projected by
/// [`SEMANTIC_SOURCE_COLUMNS`] (the columns after the creator-credit ones)
/// from a database row, in the documented kind/source order.
pub(crate) fn extract_semantic_from_row(
    row: &tokio_postgres::Row,
) -> Result<Vec<SemanticCredit>, tokio_postgres::Error> {
    // Column indices are owned by the scoped loader's SELECT list, which
    // appends SEMANTIC_SOURCE_COLUMNS after CREDIT_SOURCE_COLUMNS
    // (columns 1..=3); semantic sources therefore start at column 4.
    let mut sources: Vec<(SemanticKind, &'static str, Option<String>)> = Vec::new();
    let kinds = [
        SemanticKind::Character,
        SemanticKind::Team,
        SemanticKind::StoryArc,
    ];
    for (kind_index, kind) in kinds.iter().enumerate() {
        for (slot, source) in kind.source_names().iter().enumerate() {
            let column = 4 + kind_index * 4 + slot;
            let raw: Option<String> = row.try_get(column)?;
            sources.push((*kind, source, raw));
        }
    }
    let borrowed: Vec<(SemanticKind, &'static str, Option<&str>)> = sources
        .iter()
        .map(|(kind, source, raw)| (*kind, *source, raw.as_deref()))
        .collect();
    Ok(extract_semantic_credits(&borrowed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(
        character_sources: [Option<&str>; 4],
    ) -> Vec<(SemanticKind, &'static str, Option<&str>)> {
        let names = [
            "characters",
            "character_credits",
            "raw.characters",
            "raw.credits",
        ];
        names
            .iter()
            .zip(character_sources)
            .map(|(name, raw)| (SemanticKind::Character, *name, raw))
            .collect()
    }

    fn keys(credits: &[SemanticCredit]) -> Vec<(SemanticKind, i64, &'static str)> {
        credits
            .iter()
            .map(|c| (c.kind, c.external_id, c.source))
            .collect()
    }

    #[test]
    fn canonical_only_parses_each_kind_sorted_by_kind_and_id() {
        let sources = [
            (
                SemanticKind::StoryArc,
                "story_arcs",
                Some(r#"[{"id":30,"name":"Arc"}]"#),
            ),
            (
                SemanticKind::Character,
                "characters",
                Some(r#"[{"id":2,"name":"Cyclops"},{"id":1,"name":"Wolverine"}]"#),
            ),
            (
                SemanticKind::Team,
                "teams",
                Some(r#"[{"id":20,"name":"X-Men"}]"#),
            ),
        ];
        let credits = extract_semantic_credits(&sources);
        assert_eq!(
            keys(&credits),
            vec![
                (SemanticKind::Character, 1, "characters"),
                (SemanticKind::Character, 2, "characters"),
                (SemanticKind::Team, 20, "teams"),
                (SemanticKind::StoryArc, 30, "story_arcs"),
            ]
        );
        assert_eq!(credits[0].display_name, "Wolverine");
        let features: Vec<AffinityFeature> =
            credits.iter().map(SemanticCredit::to_feature).collect();
        let namespaces: Vec<&str> = features.iter().map(|f| f.namespace.as_str()).collect();
        assert_eq!(
            namespaces,
            vec!["character", "character", "team", "story_arc"]
        );
        assert_eq!(credits[0].to_feature().source, "characters");
    }

    #[test]
    fn empty_or_absent_canonical_falls_back_to_provider_shaped() {
        let provider = Some(r#"[{"id":1,"name":"Wolverine"}]"#);
        for canonical in [None, Some("[]"), Some("null"), Some("not json")] {
            let credits = extract_semantic_credits(&texts([canonical, provider, None, None]));
            assert_eq!(
                keys(&credits),
                vec![(SemanticKind::Character, 1, "character_credits")],
                "canonical {canonical:?}"
            );
        }
    }

    #[test]
    fn same_entity_in_two_sources_appears_once_with_canonical_provenance() {
        let credits = extract_semantic_credits(&texts([
            Some(r#"[{"id":1,"name":"Wolverine"}]"#),
            Some(r#"[{"id":1,"name":"Logan"},{"id":2,"name":"Cyclops"}]"#),
            None,
            None,
        ]));
        assert_eq!(
            keys(&credits),
            vec![
                (SemanticKind::Character, 1, "characters"),
                (SemanticKind::Character, 2, "character_credits"),
            ]
        );
        assert_eq!(credits[0].display_name, "Wolverine");
        // The alternate label is identity evidence for tag proof, not a
        // second feature.
        assert_eq!(credits[0].aliases, BTreeSet::from(["Logan".to_string()]));
        assert!(credits[1].aliases.is_empty());
    }

    #[test]
    fn aliases_accumulate_across_all_sources() {
        let credits = extract_semantic_credits(&texts([
            Some(r#"[{"id":1,"name":"Wolverine"}]"#),
            Some(r#"[{"id":1,"name":"Logan"},{"id":1,"name":"James Howlett"}]"#),
            Some(r#"[{"id":1,"name":"Patch"}]"#),
            None,
        ]));
        assert_eq!(credits.len(), 1);
        assert_eq!(credits[0].display_name, "Wolverine");
        assert_eq!(
            credits[0].aliases,
            BTreeSet::from([
                "James Howlett".to_string(),
                "Logan".to_string(),
                "Patch".to_string(),
            ])
        );
    }

    #[test]
    fn string_ids_parse_and_malformed_entries_are_skipped() {
        let credits = extract_semantic_credits(&texts([
            Some(
                r#"[{"id":"42","name":"  Storm  "},{"id":"not-a-number","name":"Bad"},
                   {"name":"Name Only"},{"id":7,"name":"   "},{"id":8},
                   {"id":0,"name":"Zero"},{"id":"0","name":"Zero as text"},
                   {"id":-1,"name":"Negative"},{"id":18446744073709551615,"name":"Overflow"},
                   "not-an-object",null,{"id":42,"name":"Storm Duplicate"}]"#,
            ),
            None,
            None,
            None,
        ]));
        assert_eq!(
            keys(&credits),
            vec![(SemanticKind::Character, 42, "characters")]
        );
        assert_eq!(credits[0].display_name, "Storm");
    }

    #[test]
    fn raw_provider_sources_participate_after_top_level() {
        let credits = extract_semantic_credits(&texts([
            None,
            None,
            Some(r#"[{"id":5,"name":"Raw Canonical"}]"#),
            Some(r#"[{"id":5,"name":"Raw Legacy Twin"},{"id":6,"name":"Raw Legacy"}]"#),
        ]));
        assert_eq!(
            keys(&credits),
            vec![
                (SemanticKind::Character, 5, "raw.characters"),
                (SemanticKind::Character, 6, "raw.credits"),
            ]
        );
    }

    #[test]
    fn same_id_in_different_kinds_stays_separate() {
        let sources = [
            (
                SemanticKind::Character,
                "characters",
                Some(r#"[{"id":9,"name":"Hero"}]"#),
            ),
            (
                SemanticKind::Team,
                "teams",
                Some(r#"[{"id":9,"name":"Nine Team"}]"#),
            ),
        ];
        let credits = extract_semantic_credits(&sources);
        assert_eq!(credits.len(), 2);
        assert_ne!(
            credits[0].to_feature().namespace,
            credits[1].to_feature().namespace
        );
    }
}
