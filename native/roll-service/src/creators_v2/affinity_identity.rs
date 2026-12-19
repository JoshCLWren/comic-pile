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
//!
//! Timing and origin (#7171): a tag feature carries its earliest effective
//! assignment time and `FeatureOrigin::TAG`; provider metadata carries
//! `PROVIDER` and no timestamp (stable backfill). A proven merge unions the
//! origins into one identity and, because the provider path is always
//! available, drops the tag timestamp; tag-only duplicates keep the earliest.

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
const UNPREFIXED_OPERATIONAL_LABELS: &[&str] =
    &["physical", "physical comics", "unreleased comics"];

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
/// (`tag:<id>`); unproven tags keep their own `tag:<name>` identity. The
/// earliest assignment time of the tag's effective sources is preserved so
/// the as-of-rating comparison can exclude tags assigned after the rating.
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
        let assigned_at = tag
            .sources
            .iter()
            .map(|source| source.assigned_at.timestamp())
            .min()
            .unwrap_or(0);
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
                out.push(AffinityFeature::from_tag(
                    namespace,
                    stable_id,
                    label,
                    provenance,
                    assigned_at,
                ));
            }
            None => out.push(AffinityFeature::from_tag(
                namespace,
                format!("tag:{name}"),
                name,
                provenance,
                assigned_at,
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
                existing.origin = existing.origin.merged(feature.origin);
                // A proven tag merged into a provider identity cannot leak
                // an identity the metadata already provides; the provider
                // path is always available, so the merged feature is too.
                // Two tag-only copies keep the earliest assignment.
                existing.assigned_at = if existing.origin.is_provider() {
                    None
                } else {
                    match (existing.assigned_at, feature.assigned_at) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    }
                };
            }
        }
    }
    by_identity.into_values().collect()
}

#[cfg(test)]
mod tests;
