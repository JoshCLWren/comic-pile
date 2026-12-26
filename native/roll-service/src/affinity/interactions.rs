//! Bounded creator-by-tag interaction features (#7171).
//!
//! Interaction columns are derived only from pairs with distinct historical
//! support in train and are capped, so the feature space cannot grow
//! combinatorially. A pair present together on one issue is one identity.

use super::engine::PreparedRow;
use super::{AffinityFeature, FeatureKey};
use std::collections::BTreeMap;

/// Hard bounds for creator-by-tag interactions (#7171): only pairs with
/// distinct historical support are eligible, and at most a handful are ever
/// expanded, so the feature space cannot grow combinatorially.
const MAX_INTERACTION_PAIRS: usize = 8;
const MIN_INTERACTION_SUPPORT: usize = 5;

pub(super) type InteractionPair = (FeatureKey, FeatureKey);

/// Bounded creator-by-tag pairs with distinct-issue support in train,
/// ordered by support then identity. Empty when the support gate declines.
pub(super) fn interaction_pairs(rows: &[PreparedRow]) -> Vec<InteractionPair> {
    let mut support: BTreeMap<InteractionPair, usize> = BTreeMap::new();
    for row in rows {
        let creators = row
            .features
            .iter()
            .filter(|(_, feature)| feature.origin.is_provider())
            .map(|(key, _)| key);
        let tags: Vec<&FeatureKey> = row
            .features
            .iter()
            .filter(|(_, feature)| feature.origin.is_tag())
            .map(|(key, _)| key)
            .collect();
        for creator in creators {
            for tag in &tags {
                if creator == *tag {
                    continue;
                }
                *support
                    .entry((creator.clone(), (*tag).clone()))
                    .or_insert(0) += 1;
            }
        }
    }
    let mut eligible: Vec<(InteractionPair, usize)> = support
        .into_iter()
        .filter(|(_, count)| *count >= MIN_INTERACTION_SUPPORT)
        .collect();
    eligible.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    eligible
        .into_iter()
        .take(MAX_INTERACTION_PAIRS)
        .map(|(pair, _)| pair)
        .collect()
}

fn interaction_key(pair: &InteractionPair) -> FeatureKey {
    (
        "creator_tag_interaction".to_string(),
        format!("{}:{}|{}:{}", pair.0 .0, pair.0 .1, pair.1 .0, pair.1 .1),
    )
}

/// Add one interaction feature per eligible pair present together on a row.
pub(super) fn with_interactions(
    rows: &[PreparedRow],
    pairs: &[InteractionPair],
) -> Vec<PreparedRow> {
    rows.iter()
        .map(|row| {
            let mut augmented = row.clone();
            for pair in pairs {
                let (Some(creator), Some(tag)) =
                    (row.features.get(&pair.0), row.features.get(&pair.1))
                else {
                    continue;
                };
                let key = interaction_key(pair);
                let label = format!("{} × {}", creator.display_label, tag.display_label);
                augmented.features.entry(key.clone()).or_insert_with(|| {
                    std::sync::Arc::new(
                        AffinityFeature::new(key.0, key.1, label, "creator-tag-interaction")
                            .with_origin(creator.origin.merged(tag.origin)),
                    )
                });
            }
            augmented
        })
        .collect()
}

/// Give the target the same interaction identities its own members form.
pub(super) fn with_target_interactions(
    target: &mut BTreeMap<FeatureKey, AffinityFeature>,
    pairs: &[InteractionPair],
) {
    for pair in pairs {
        let (Some(creator), Some(tag)) = (target.get(&pair.0), target.get(&pair.1)) else {
            continue;
        };
        let key = interaction_key(pair);
        let label = format!("{} × {}", creator.display_label, tag.display_label);
        let origin = creator.origin.merged(tag.origin);
        target.entry(key.clone()).or_insert_with(|| {
            AffinityFeature::new(key.0, key.1, label, "creator-tag-interaction").with_origin(origin)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::interaction_key;

    #[test]
    fn interaction_key_keeps_namespaces_for_same_stable_ids() {
        let writer_character = (
            ("creator:writer".to_string(), "person:100".to_string()),
            ("character".to_string(), "5".to_string()),
        );
        let penciler_character = (
            ("creator:penciler".to_string(), "person:100".to_string()),
            ("character".to_string(), "5".to_string()),
        );
        let writer_location = (
            ("creator:writer".to_string(), "person:100".to_string()),
            ("location".to_string(), "5".to_string()),
        );

        let a = interaction_key(&writer_character);
        let b = interaction_key(&penciler_character);
        let c = interaction_key(&writer_location);

        assert_ne!(
            a, b,
            "same stable ids under different creator namespaces must not collapse"
        );
        assert_ne!(
            a, c,
            "same stable ids under different tag namespaces must not collapse"
        );
        assert_eq!(a.0, "creator_tag_interaction");
        assert_eq!(a.1, "creator:writer:person:100|character:5");
    }
}
