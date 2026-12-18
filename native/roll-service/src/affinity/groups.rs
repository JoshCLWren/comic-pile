//! Namespace-neutral feature groups for the affinity response (#7172).
//!
//! Groups summarize an issue's deduplicated target features by namespace so
//! a client can render coverage, provenance and evidence for any feature
//! producer without a creator-specific field or per-namespace endpoint.

use super::{AffinityFeature, FeatureGroup, FeatureKey};
use std::collections::{BTreeMap, BTreeSet};

/// Human-readable label for a programmatic namespace identifier. The core
/// never interprets known creator strings; separators simply become word
/// breaks and each word is title-cased.
pub(super) fn namespace_display_label(namespace: &str) -> String {
    let mut out = String::new();
    for word in namespace.split([':', '_', '-']).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(&chars.as_str().to_ascii_lowercase());
        }
    }
    out
}

/// Build one group per namespace present on the target, in canonical
/// namespace order. `known` reports whether a target feature was matched by
/// the fitted model; unknown features count toward the total and coverage
/// only, never as zero taste.
pub(super) fn feature_groups(
    target: &BTreeMap<FeatureKey, AffinityFeature>,
    known: impl Fn(&FeatureKey) -> bool,
) -> Vec<FeatureGroup> {
    struct Accum {
        sources: BTreeSet<String>,
        known: usize,
        total: usize,
    }
    let mut by_namespace: BTreeMap<(String, String), Accum> = BTreeMap::new();
    for (key, feature) in target {
        let entry = by_namespace
            .entry(key.clone())
            .or_insert_with(|| Accum {
                sources: BTreeSet::new(),
                known: 0,
                total: 0,
            });
        entry.total += 1;
        if known(key) {
            entry.known += 1;
        }
        let source = feature.source.trim();
        if !source.is_empty() {
            entry.sources.insert(source.to_string());
        }
    }
    let mut groups: Vec<FeatureGroup> = by_namespace
        .into_iter()
        .map(|((namespace, _), acc)| FeatureGroup {
            display_label: namespace_display_label(&namespace),
            namespace,
            sources: acc.sources.into_iter().collect(),
            known_features: acc.known,
            total_features: acc.total,
            coverage: if acc.total == 0 {
                0.0
            } else {
                acc.known as f64 / acc.total as f64
            },
        })
        .collect();
    groups.sort_by(|a, b| a.namespace.cmp(&b.namespace));
    groups
}
