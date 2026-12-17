//! Tag category policy and proven-identity dedupe for affinity features
//! (#7170, slice of #7025).
//!
//! Effective tags mix taste signals with operational bookkeeping, and a
//! namespaced tag (e.g. `character:wolverine`) can describe the same
//! provider entity as a metadata feature. Feeding raw tags to the model
//! would let administrative tags and double votes distort it, so tags
//! become features only through this transparent policy:
//!
//! | Tag form | Category | Feature namespace |
//! |---|---|---|
//! | `character:<name>` | semantic | provider kind namespace (`character`) |
//! | `team:<name>` | semantic | `team` |
//! | `story_arc:<name>` (also `storyarc:`/`story-arc:`) | semantic | `story_arc` |
//! | `creator:<role>:<name>` | semantic | `creator:<normalized role>` |
//! | `custom:<name>` | semantic | `custom` |
//! | unprefixed (no `:`) | semantic custom content | `custom` |
//! | `physical:`, `unreleased:`, `release:`/`releases:`, `progress:`, `reading:`/`read:`, `roll:`, `exclude:`/`excluded:`/`exclusion:`, `owned:`, `borrowed:`, `condition:`, `format:`, `purchase:`/`purchased:`, `sold:`, `wishlist:`, `backlog:`, `storage:`, `location:` | administrative | excluded |
//! | any other prefixed form, or a role-qualified creator tag with an empty role/name | unknown → conservative | excluded |
//!
//! Unknown categories are documented here and treated conservatively:
//! never silently as taste. Unprefixed tags are the documented custom-
//! content form, so an explicitly assigned tag can support a prediction
//! without any provider mapping.
//!
//! Identity resolution, per semantic tag: the tag resolves to a provider
//! stable id only when identity is proven — first when the carrying issue
//! itself confirms exactly one provider feature in the tag's namespace
//! whose normalized display label equals the tag name, then when the
//! whole loaded namespace/name set maps that name to exactly one
//! provider id. Otherwise the tag keeps its own stable identity
//! (`tag:<name>` in its namespace). Names are never merged across
//! namespaces or across ambiguous same-name entities. A proven merge
//! keeps the original tag id as provenance (`tag:<id>` appended to the
//! provider feature's source); the loader's owner scoping already
//! guarantees private tags are only ever resolved within the reader's
//! own loaded population.

use super::tag_features::AffinityTag;
use crate::affinity::AffinityFeature;
use std::collections::{BTreeMap, BTreeSet};

/// Prefixes treated as administrative/operational bookkeeping. The full
/// documented table lives in the module docs above; keep both in sync.
const ADMINISTRATIVE_PREFIXES: &[&str] = &[
    "physical",
    "unreleased",
    "release",
    "releases",
    "progress",
    "reading",
    "read",
    "roll",
    "exclude",
    "excluded",
    "exclusion",
    "owned",
    "borrowed",
    "condition",
    "format",
    "purchase",
    "purchased",
    "sold",
    "wishlist",
    "backlog",
    "storage",
    "location",
];

/// Unprefixed labels that are Roll bookkeeping, not taste content. The
/// namespaced bookkeeping forms (e.g. `physical:floppy`) are excluded by
/// `ADMINISTRATIVE_PREFIXES`; these are the bare colonless forms that
/// `classify_tag` would otherwise admit as custom content. Genuine
/// unprefixed content such as `Moody` or `physical comedy` is preserved.
const UNPREFIXED_OPERATIONAL_LABELS: &[&str] = &["physical comics", "unreleased comics"];

/// Semantic single-word prefixes mapped to their feature namespace.
const SEMANTIC_PREFIXES: &[(&str, &str)] = &[
    ("character", "character"),
    ("team", "team"),
    ("story_arc", "story_arc"),
    ("storyarc", "story_arc"),
    ("story-arc", "story_arc"),
    ("custom", "custom"),
];

/// Category of one normalized tag under the policy table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TagClass {
    /// Participates as a feature in this namespace under this name.
    Semantic { namespace: String, name: String },
    /// Administrative/operational bookkeeping: excluded.
    Administrative,
    /// Undocumented prefixed form: excluded conservatively, never taste.
    Unknown,
}

/// Same normalization the tags writer applies (`tags.rs`): whitespace
/// collapsed, lowercased.
fn normalize_name(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Classify one tag's normalized name. `normalize_role` is the shared
/// creator-role normalization, passed in so creator-role tags land in
/// the same `creator:<role>` namespaces as credit features.
pub(crate) fn classify_tag(
    normalized_name: &str,
    normalize_role: impl Fn(&str) -> Option<String>,
) -> TagClass {
    let Some((prefix, rest)) = normalized_name.split_once(':') else {
        // Unprefixed custom content: participates under its own name,
        // unless it is a documented operational label.
        if UNPREFIXED_OPERATIONAL_LABELS.contains(&normalized_name) {
            return TagClass::Unknown;
        }
        return TagClass::Semantic {
            namespace: "custom".to_string(),
            name: normalized_name.to_string(),
        };
    };
    let prefix = prefix.trim();
    let rest = rest.trim();
    if prefix == "creator" {
        let Some((role, name)) = rest.split_once(':') else {
            return TagClass::Unknown;
        };
        let (Some(role), name) = (normalize_role(role.trim()), normalize_name(name)) else {
            return TagClass::Unknown;
        };
        if name.is_empty() {
            return TagClass::Unknown;
        }
        return TagClass::Semantic {
            namespace: format!("creator:{role}"),
            name,
        };
    }
    if ADMINISTRATIVE_PREFIXES.contains(&prefix) {
        return TagClass::Administrative;
    }
    if let Some((_, namespace)) = SEMANTIC_PREFIXES.iter().find(|(p, _)| *p == prefix) {
        let name = normalize_name(rest);
        if name.is_empty() {
            return TagClass::Unknown;
        }
        return TagClass::Semantic {
            namespace: namespace.to_string(),
            name,
        };
    }
    TagClass::Unknown
}

/// Population-wide provider identity index: `(namespace, normalized
/// display label) -> distinct provider stable ids` over every provider
/// feature in the loaded population.
#[derive(Default)]
pub(crate) struct ProviderIdentityIndex {
    by_ns_name: BTreeMap<(String, String), BTreeSet<String>>,
}

impl ProviderIdentityIndex {
    pub(crate) fn build<'a>(features: impl Iterator<Item = &'a AffinityFeature>) -> Self {
        let mut by_ns_name: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
        for feature in features {
            by_ns_name
                .entry((
                    feature.namespace.clone(),
                    normalize_name(&feature.display_label),
                ))
                .or_default()
                .insert(feature.stable_id.clone());
        }
        Self { by_ns_name }
    }

    /// The one globally unambiguous provider id for this namespace/name,
    /// if the whole loaded set agrees on exactly one.
    fn global_match(&self, namespace: &str, name: &str) -> Option<&str> {
        let ids = self
            .by_ns_name
            .get(&(namespace.to_string(), name.to_string()))?;
        exactly_one(ids.iter().map(String::as_str))
    }
}

fn exactly_one<'a>(mut iter: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let first = iter.next()?;
    iter.next().is_none().then_some(first)
}

/// Resolve a semantic tag to a proven provider stable id: first the
/// carrying issue's own provider features (exactly one distinct id with
/// a matching normalized label in the namespace), then the population
/// index (exactly one id loaded-wide). A local match proves nothing when
/// the same normalized name maps to multiple provider ids globally — the
/// name is ambiguous regardless of the carrying issue's own view.
fn resolve_proven(
    namespace: &str,
    name: &str,
    local_provider_features: &[AffinityFeature],
    index: &ProviderIdentityIndex,
) -> Option<String> {
    let local: BTreeSet<&str> = local_provider_features
        .iter()
        .filter(|f| f.namespace == namespace && normalize_name(&f.display_label) == name)
        .map(|f| f.stable_id.as_str())
        .collect();
    if let Some(id) = exactly_one(local.iter().copied()) {
        // The carrying issue confirms one id for this name; the population
        // must not contradict it. If the same name maps to multiple ids
        // globally, the tag stays ambiguous and keeps its own identity.
        let global_ids: BTreeSet<&str> = index
            .by_ns_name
            .get(&(namespace.to_string(), name.to_string()))
            .map(|ids| ids.iter().map(String::as_str).collect())
            .unwrap_or_default();
        if global_ids.len() <= 1 {
            return Some(id.to_string());
        }
        return None;
    }
    index.global_match(namespace, name).map(str::to_string)
}

/// Features contributed by one issue's tags, given that issue's provider
/// features and the population index. Administrative and unknown tags
/// contribute nothing; proven tags carry the tag id as provenance
/// (`tag:<id>`); unproven tags keep their own `tag:<name>` identity.
pub(crate) fn tag_features_for_issue(
    tags: &[AffinityTag],
    local_provider_features: &[AffinityFeature],
    index: &ProviderIdentityIndex,
    normalize_role: impl Fn(&str) -> Option<String>,
) -> Vec<AffinityFeature> {
    let mut out = Vec::new();
    for tag in tags {
        let TagClass::Semantic { namespace, name } =
            classify_tag(&tag.normalized_name, &normalize_role)
        else {
            continue;
        };
        let provenance = format!("tag:{}", tag.id);
        match resolve_proven(&namespace, &name, local_provider_features, index) {
            Some(stable_id) => {
                let label = local_provider_features
                    .iter()
                    .find(|f| {
                        f.namespace == namespace
                            && f.stable_id == stable_id
                            && normalize_name(&f.display_label) == name
                    })
                    .map(|f| f.display_label.clone())
                    .unwrap_or_else(|| name.clone());
                out.push(AffinityFeature::new(
                    namespace, stable_id, label, provenance,
                ));
            }
            None => out.push(AffinityFeature::new(
                namespace,
                format!("tag:{name}"),
                name,
                provenance,
            )),
        }
    }
    out
}

/// Merge tag features into one issue's provider features by
/// `(namespace, stable_id)` identity. A proven tag landing on an
/// existing provider feature appends its `tag:<id>` provenance to that
/// feature's source instead of voting twice; duplicate tag features
/// (e.g. private and global rows with the same name) merge provenance
/// the same way. Output order is `(namespace, stable_id)` — the
/// deterministic order the loader already produced via `BTreeSet`.
pub(crate) fn merge_tag_features(
    provider_features: Vec<AffinityFeature>,
    tag_features: Vec<AffinityFeature>,
) -> Vec<AffinityFeature> {
    let mut by_identity: BTreeMap<(String, String), AffinityFeature> = BTreeMap::new();
    for feature in provider_features.into_iter().chain(tag_features) {
        match by_identity.entry((feature.namespace.clone(), feature.stable_id.clone())) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(feature);
            }
            std::collections::btree_map::Entry::Occupied(mut slot) => {
                let existing = slot.get_mut();
                if existing.source != feature.source {
                    existing.source = format!("{}+{}", existing.source, feature.source);
                }
            }
        }
    }
    by_identity.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creators_v2::normalize_manual_role;

    fn tag(id: i32, name: &str) -> AffinityTag {
        AffinityTag {
            id,
            normalized_name: normalize_name(name),
            scope: "global".to_string(),
            sources: BTreeSet::new(),
        }
    }

    fn provider(namespace: &str, stable_id: &str, label: &str) -> AffinityFeature {
        AffinityFeature::new(namespace, stable_id, label, "provider-meta")
    }

    #[test]
    fn policy_table_classifies_semantic_admin_and_unknown() {
        let cases: Vec<(&str, TagClass)> = vec![
            (
                "character:wolverine",
                TagClass::Semantic {
                    namespace: "character".into(),
                    name: "wolverine".into(),
                },
            ),
            (
                "team:x-men",
                TagClass::Semantic {
                    namespace: "team".into(),
                    name: "x-men".into(),
                },
            ),
            (
                "story_arc:weapon x",
                TagClass::Semantic {
                    namespace: "story_arc".into(),
                    name: "weapon x".into(),
                },
            ),
            (
                "creator:cover artist:mark texeira",
                TagClass::Semantic {
                    namespace: "creator:cover".into(),
                    name: "mark texeira".into(),
                },
            ),
            (
                "creator:penciller:mark texeira",
                TagClass::Semantic {
                    namespace: "creator:penciler".into(),
                    name: "mark texeira".into(),
                },
            ),
            (
                "moody",
                TagClass::Semantic {
                    namespace: "custom".into(),
                    name: "moody".into(),
                },
            ),
            ("physical:floppy", TagClass::Administrative),
            ("unreleased:next issue", TagClass::Administrative),
            ("release:2027", TagClass::Administrative),
            ("progress:halfway", TagClass::Administrative),
            ("roll:excluded", TagClass::Administrative),
            ("exclude:spoilers", TagClass::Administrative),
            ("mystery:thing", TagClass::Unknown),
            ("creator:writer", TagClass::Unknown),
            ("creator::name", TagClass::Unknown),
            ("character:", TagClass::Unknown),
            // Bare operational labels are excluded even though colonless
            // content otherwise participates as custom.
            ("physical comics", TagClass::Unknown),
            ("unreleased comics", TagClass::Unknown),
            // Genuine unprefixed content is preserved, including a label
            // that happens to start with an administrative word.
            (
                "moody",
                TagClass::Semantic {
                    namespace: "custom".into(),
                    name: "moody".into(),
                },
            ),
            (
                "physical comedy",
                TagClass::Semantic {
                    namespace: "custom".into(),
                    name: "physical comedy".into(),
                },
            ),
        ];
        for (raw, expected) in cases {
            assert_eq!(
                classify_tag(&normalize_name(raw), normalize_manual_role),
                expected,
                "{raw}"
            );
        }
    }

    #[test]
    fn local_unique_match_proves_identity() {
        let local = vec![provider("character", "9001", "Wolverine")];
        let index = ProviderIdentityIndex::build(local.iter());
        let out = tag_features_for_issue(
            &[tag(7, "character:wolverine")],
            &local,
            &index,
            normalize_manual_role,
        );
        assert_eq!(
            out,
            vec![AffinityFeature::new(
                "character",
                "9001",
                "Wolverine",
                "tag:7"
            )]
        );
    }

    #[test]
    fn ambiguous_names_stay_distinct_without_double_vote() {
        // Two provider ids share the label locally and globally: no proof.
        let local = vec![
            provider("character", "9001", "Wolverine"),
            provider("character", "9002", "Wolverine"),
        ];
        let index = ProviderIdentityIndex::build(local.iter());
        let out = tag_features_for_issue(
            &[tag(7, "character:wolverine")],
            &local,
            &index,
            normalize_manual_role,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].namespace, "character");
        assert_eq!(out[0].stable_id, "tag:wolverine");
        assert_eq!(out[0].source, "tag:7");
        // Merging keeps provider features and the tag's own identity apart.
        let merged = merge_tag_features(local, out);
        assert_eq!(merged.len(), 3);
    }

    #[test]
    fn global_unique_match_proves_identity_across_issues() {
        let local: Vec<AffinityFeature> = Vec::new();
        let elsewhere = [provider("character", "9001", "Wolverine")];
        let index = ProviderIdentityIndex::build(elsewhere.iter());
        let out = tag_features_for_issue(
            &[tag(9, "character:wolverine")],
            &local,
            &index,
            normalize_manual_role,
        );
        assert_eq!(out[0].stable_id, "9001");
        assert_eq!(out[0].source, "tag:9");
    }

    #[test]
    fn namespaces_never_merge_across_kinds() {
        // A team named Wolverine does not prove a character tag.
        let local = vec![provider("team", "20", "Wolverine")];
        let index = ProviderIdentityIndex::build(local.iter());
        let out = tag_features_for_issue(
            &[tag(3, "character:wolverine")],
            &local,
            &index,
            normalize_manual_role,
        );
        assert_eq!(out[0].stable_id, "tag:wolverine");
    }

    #[test]
    fn creator_role_tag_dedupes_against_credit_feature() {
        let local = vec![provider("creator:writer", "100", "Writer One")];
        let index = ProviderIdentityIndex::build(local.iter());
        let merged = merge_tag_features(
            local.clone(),
            tag_features_for_issue(
                &[tag(5, "creator:writer:writer one")],
                &local,
                &index,
                normalize_manual_role,
            ),
        );
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].source, "provider-meta+tag:5");
    }

    #[test]
    fn administrative_and_unknown_tags_contribute_nothing() {
        let out = tag_features_for_issue(
            &[
                tag(1, "physical:floppy"),
                tag(2, "mystery:thing"),
                tag(3, "roll:excluded"),
            ],
            &[],
            &ProviderIdentityIndex::default(),
            normalize_manual_role,
        );
        assert!(out.is_empty());
    }

    #[test]
    fn unprefixed_custom_tag_participates_without_mapping() {
        let out = tag_features_for_issue(
            &[tag(4, "Moody")],
            &[],
            &ProviderIdentityIndex::default(),
            normalize_manual_role,
        );
        assert_eq!(
            out,
            vec![AffinityFeature::new(
                "custom",
                "tag:moody",
                "moody",
                "tag:4"
            )]
        );
    }
}
