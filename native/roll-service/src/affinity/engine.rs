//! Fitting and prediction engine for the affinity core (#7023 slice 1).

use super::groups::feature_groups;
use super::interactions::{interaction_pairs, with_interactions, with_target_interactions};
use super::selection::{backtest_prepared, fit_nonnegative_ridge};
use super::Pooling;
use super::{
    AffinityConfig, AffinityFeature, AffinityPrediction, AffinityStatus, FeatureContribution,
    FeatureFamily, FeatureKey, IssueReadStatus, NamespaceCoefficient, RatedIssue, SelectedModel,
    TagTiming, DEFAULT_ESTIMATE,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(super) struct PreparedRow {
    pub(super) issue_id: String,
    pub(super) rating: f64,
    pub(super) rated_at: i64,
    pub(super) batch_id: Option<String>,
    pub(super) series_id: Option<String>,
    pub(super) read_status: IssueReadStatus,
    pub(super) features: BTreeMap<FeatureKey, AffinityFeature>,
}

/// Deduplicate features inside one issue (identity repeats vote once) and
/// drop features without a stable identity. Duplicates merge provenance:
/// origin flags union and the earliest tag timestamp survives.
pub(super) fn dedupe_features(
    features: &[AffinityFeature],
) -> BTreeMap<FeatureKey, AffinityFeature> {
    let mut sorted: Vec<AffinityFeature> =
        features.iter().filter(|f| f.usable()).cloned().collect();
    sorted.sort();
    let mut out: BTreeMap<FeatureKey, AffinityFeature> = BTreeMap::new();
    for feature in sorted {
        match out.entry(feature.key()) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(feature);
            }
            std::collections::btree_map::Entry::Occupied(mut slot) => {
                let kept = slot.get_mut();
                kept.origin = kept.origin.merged(feature.origin);
                kept.assigned_at = if kept.origin.is_provider() {
                    // Provider metadata is always available; a merged tag
                    // cannot gate an identity the metadata already supplies.
                    None
                } else {
                    match (kept.assigned_at, feature.assigned_at) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    }
                };
                if !feature.source.is_empty() && !kept.source.contains(&feature.source) {
                    kept.source = format!("{}+{}", kept.source, feature.source);
                }
            }
        }
    }
    out
}

/// Validate, optionally exclude the target, and keep one authoritative row
/// per canonical issue: the latest `rated_at` wins (ties break by batch,
/// then rating, deterministically). Returns `(rows, ignored_count)`.
pub(super) fn prepare(
    history: &[RatedIssue],
    exclude_issue_id: Option<&str>,
    cfg: &AffinityConfig,
) -> (Vec<PreparedRow>, usize) {
    let mut ignored = 0usize;
    let mut candidates: Vec<PreparedRow> = Vec::with_capacity(history.len());
    for row in history {
        let issue_id = row.issue_id.trim();
        if issue_id.is_empty()
            || !row.rating.is_finite()
            || row.rating < cfg.min_rating
            || row.rating > cfg.max_rating
        {
            ignored += 1;
            continue;
        }
        if Some(issue_id) == exclude_issue_id.map(str::trim) {
            continue;
        }
        candidates.push(PreparedRow {
            issue_id: issue_id.to_string(),
            rating: row.rating,
            rated_at: row.rated_at,
            batch_id: row.batch_id.clone(),
            series_id: row.series_id.clone(),
            read_status: row.read_status,
            features: dedupe_features(&row.features),
        });
    }
    candidates.sort_by(|a, b| {
        a.issue_id
            .cmp(&b.issue_id)
            .then(a.rated_at.cmp(&b.rated_at))
            .then(a.batch_id.cmp(&b.batch_id))
            .then(
                a.rating
                    .partial_cmp(&b.rating)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    let mut rows: Vec<PreparedRow> = Vec::with_capacity(candidates.len());
    for row in candidates {
        if let Some(last) = rows.last_mut() {
            let last: &mut PreparedRow = last;
            if last.issue_id == row.issue_id {
                *last = row;
                continue;
            }
        }
        rows.push(row);
    }
    (rows, ignored)
}

pub(super) fn chronological(rows: &[PreparedRow]) -> Vec<PreparedRow> {
    let mut rows: Vec<PreparedRow> = rows.to_vec();
    rows.sort_by(|a, b| {
        a.rated_at
            .cmp(&b.rated_at)
            .then(a.batch_id.cmp(&b.batch_id))
            .then(a.issue_id.cmp(&b.issue_id))
    });
    rows
}

/// The same rows with only the features a compared family admits. Folds are
/// computed before this projection, so every family sees identical rows.
pub(super) fn project_family(rows: &[PreparedRow], family: FeatureFamily) -> Vec<PreparedRow> {
    rows.iter()
        .map(|row| {
            let mut projected = row.clone();
            projected
                .features
                .retain(|_, feature| feature.origin.admits(family));
            projected
        })
        .collect()
}

/// Drop tag-supported features assigned after the row's rating. Provider
/// metadata carries no assignment time and stays (stable backfill, labelled
/// by `TagTiming`), and a proven tag merged into a provider identity is
/// already available through that identity.
pub(super) fn project_timing(rows: &[PreparedRow], timing: TagTiming) -> Vec<PreparedRow> {
    match timing {
        TagTiming::Retrospective => rows.to_vec(),
        TagTiming::AsOfRating => rows
            .iter()
            .map(|row| {
                let mut projected = row.clone();
                projected.features.retain(|_, feature| {
                    feature
                        .assigned_at
                        .is_none_or(|assigned_at| assigned_at <= row.rated_at)
                });
                projected
            })
            .collect(),
    }
}

#[derive(Debug, Clone)]
pub(super) struct Fit {
    pub(super) mean: f64,
    /// Shrunken per-entity effects: `sum(rating - mean) / (n + shrinkage)`.
    pub(super) effects: BTreeMap<FeatureKey, (f64, usize)>,
    pub(super) pooling: Pooling,
    pub(super) namespaces: Vec<String>,
}

pub(super) fn fit(rows: &[PreparedRow], cfg: &AffinityConfig) -> Fit {
    if rows.is_empty() {
        return Fit {
            mean: 0.0,
            pooling: Pooling::Mean,
            effects: BTreeMap::new(),
            namespaces: Vec::new(),
        };
    }
    let mean = (rows.iter().map(|r| r.rating).sum::<f64>() / rows.len() as f64)
        .clamp(cfg.min_rating, cfg.max_rating);
    let mut sums: BTreeMap<FeatureKey, (f64, usize)> = BTreeMap::new();
    let mut namespaces = BTreeSet::new();
    for row in rows {
        for key in row.features.keys() {
            let entry = sums.entry(key.clone()).or_insert((0.0, 0));
            entry.0 += row.rating - mean;
            entry.1 += 1;
            namespaces.insert(key.0.clone());
        }
    }
    let effects = sums
        .into_iter()
        .map(|(k, (sum, n))| (k, (sum / (n as f64 + cfg.shrinkage), n)))
        .collect();
    Fit {
        mean,
        effects,
        pooling: Pooling::Mean,
        namespaces: namespaces.into_iter().collect(),
    }
}

pub(super) fn pooled_map(
    row: &PreparedRow,
    fit: &Fit,
    namespaces: &[String],
) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    for ns in namespaces {
        if let Some(v) =
            fit.pooling
                .pool(row.features.keys().filter(|k| &k.0 == ns), fit, |_, _| {})
        {
            out.insert(ns.clone(), v);
        }
    }
    out
}

/// Rating, namespace-pooled values, and whether any feature was known to the
/// training fit *before* the winning rule's sign filter removed entities.
pub(super) type PooledFold = Vec<(f64, BTreeMap<String, f64>, bool)>;

pub(super) fn pool_fold(rows: &[PreparedRow], fit: &Fit) -> PooledFold {
    rows.iter()
        .map(|row| {
            let feature_known = row.features.keys().any(|key| fit.effects.contains_key(key));
            (
                row.rating,
                pooled_map(row, fit, &fit.namespaces),
                feature_known,
            )
        })
        .collect()
}

fn refit_coefficients(
    model: &SelectedModel,
    rows: &[PreparedRow],
    fit: &Fit,
    cfg: &AffinityConfig,
) -> BTreeMap<String, f64> {
    match model {
        SelectedModel::SemanticMeanEqual => {
            super::selection::semantic_coefficients(&fit.namespaces)
        }
        SelectedModel::PersonalMean => BTreeMap::new(),
        SelectedModel::EqualNamespaces | SelectedModel::FallbackEqualNamespaces => {
            fit.namespaces.iter().map(|ns| (ns.clone(), 1.0)).collect()
        }
        SelectedModel::SingleNamespace(ns) => {
            fit_nonnegative_ridge(rows, fit, std::slice::from_ref(ns), cfg)
        }
        SelectedModel::CreatorMeanRidge => {
            let creators: Vec<_> = fit
                .namespaces
                .iter()
                .filter(|ns| ns.starts_with("creator:"))
                .cloned()
                .collect();
            fit_nonnegative_ridge(rows, fit, &creators, cfg)
        }
        SelectedModel::CombinedMeanRidge
        | SelectedModel::CombinedExtremaRidge
        | SelectedModel::CombinedInteractionRidge
        | SelectedModel::ProviderMeanRidge
        | SelectedModel::TagMeanRidge
        | SelectedModel::CreatorExtremaRidge
        | SelectedModel::TagExtremaRidge
        | SelectedModel::LearnedNamespaces => {
            fit_nonnegative_ridge(rows, fit, &fit.namespaces, cfg)
        }
    }
}

/// Route one target to a compared family: the validation-best family that
/// can actually describe at least one of the target's feature origins, else
/// the personal baseline. This is how a tag-only history is selected when
/// creator evidence is absent without forcing tags on an issue they cannot
/// describe. Uses the leak-controlled as-of-rating comparison so production
/// routing does not prefer a tag family whose advantage came only from tags
/// assigned after the rated rows.
fn route_family<'a>(
    report: &'a super::BacktestReport,
    target: &BTreeMap<FeatureKey, AffinityFeature>,
) -> Option<&'a super::FamilyBacktest> {
    report
        .as_of_rating
        .families
        .iter()
        .filter(|entry| entry.family != FeatureFamily::PersonalBaseline)
        .filter(|entry| {
            target
                .values()
                .any(|feature| feature.origin.admits(entry.family))
        })
        .min_by(|a, b| {
            let left = a.validation_mae.unwrap_or(f64::INFINITY);
            let right = b.validation_mae.unwrap_or(f64::INFINITY);
            left.total_cmp(&right)
                .then(a.family.parsimony_rank().cmp(&b.family.parsimony_rank()))
        })
        .or_else(|| {
            report
                .retrospective
                .families
                .iter()
                .find(|entry| entry.family == FeatureFamily::PersonalBaseline)
        })
}

/// Predict one exact target issue from one reader's rated history. The
/// target row itself is excluded from every fitting stage even when the
/// caller includes it. Pure: identical inputs always give identical
/// outputs, and the result depends only on the history passed in.
pub fn predict_affinity(
    history: &[RatedIssue],
    target_issue_id: &str,
    target_features: &[AffinityFeature],
    config: AffinityConfig,
) -> AffinityPrediction {
    let cfg = config.sanitized();
    let (rows, ignored) = prepare(history, Some(target_issue_id), &cfg);
    let all_target = dedupe_features(target_features);
    let backtest = backtest_prepared(&rows, &cfg);
    let routed = route_family(&backtest, &all_target);
    let family = routed
        .map(|entry| entry.family)
        .unwrap_or(FeatureFamily::Combined);
    let selected_model = routed
        .map(|entry| entry.selected_model.clone())
        .unwrap_or_else(|| backtest.selected_model.clone());
    let pooling = routed
        .map(|entry| entry.pooling)
        .unwrap_or(backtest.pooling);
    let rows = project_family(&rows, family);
    let mut target: BTreeMap<FeatureKey, AffinityFeature> = all_target
        .iter()
        .filter(|(_, feature)| feature.origin.admits(family))
        .map(|(key, feature)| (key.clone(), feature.clone()))
        .collect();
    let rows = if selected_model == SelectedModel::CombinedInteractionRidge {
        let pairs = interaction_pairs(&rows);
        with_target_interactions(&mut target, &pairs);
        with_interactions(&rows, &pairs)
    } else {
        rows
    };

    let mut base = AffinityPrediction {
        status: AffinityStatus::InsufficientHistory,
        estimate: None,
        personal_mean: None,
        history_rows: rows.len(),
        ignored_rows: ignored,
        matching_evidence_issues: 0,
        known_feature_count: 0,
        target_feature_count: all_target.len(),
        coverage: 0.0,
        matched_display_labels: Vec::new(),
        coefficients: Vec::new(),
        contributions: Vec::new(),
        feature_groups: Vec::new(),
        selected_model,
        selected_family: family,
        backtest,
    };
    if rows.is_empty() {
        // Binding owner decision: a successful owned-target lookup always
        // has a numeric estimate; with no usable history the only legal
        // default is 3.5/5.
        base.estimate = Some(DEFAULT_ESTIMATE);
        base.feature_groups = feature_groups(&all_target, |_| false);
        return base;
    }

    let mut fit = fit(&rows, &cfg);
    fit.pooling = pooling;
    base.personal_mean = Some(fit.mean);
    let coefs = refit_coefficients(&base.selected_model, &rows, &fit, &cfg);
    base.coefficients = coefs
        .iter()
        .map(|(ns, c)| NamespaceCoefficient {
            namespace: ns.clone(),
            coefficient: *c,
        })
        .collect();

    let known: Vec<(&FeatureKey, &AffinityFeature)> = target
        .iter()
        .filter(|(key, _)| fit.effects.contains_key(*key))
        .collect();
    base.known_feature_count = known.len();
    if !all_target.is_empty() {
        base.coverage = known.len() as f64 / all_target.len() as f64;
    }
    let known_keys: BTreeSet<&FeatureKey> = known.iter().map(|(k, _)| *k).collect();
    base.feature_groups = feature_groups(&all_target, |key| known_keys.contains(key));
    base.matching_evidence_issues = rows
        .iter()
        .filter(|row| row.features.keys().any(|k| known_keys.contains(&k)))
        .count();
    let mut labels = BTreeSet::new();
    for (_, feature) in &known {
        let label = feature.display_label.trim();
        if !label.is_empty() {
            labels.insert(label.to_string());
        }
    }
    base.matched_display_labels = labels.into_iter().collect();

    if known.is_empty() || base.matching_evidence_issues < cfg.min_matching_evidence {
        base.status = AffinityStatus::InsufficientEvidence;
        // Binding owner decision: below the feature-evidence threshold the
        // only legal suggestion is the explicit 3.5 default.
        base.estimate = Some(DEFAULT_ESTIMATE);
        return base;
    }

    let mut parts = BTreeMap::new();
    for ns in &fit.namespaces {
        fit.pooling.pool(
            target.keys().filter(|key| &key.0 == ns),
            &fit,
            |key, part| {
                parts.insert(key, part);
            },
        );
    }
    let mut estimate = fit.mean;
    let mut contributions = Vec::with_capacity(known.len());
    for (key, feature) in &known {
        let effect = fit.effects[*key].0;
        let coefficient = coefs.get(key.0.as_str()).copied().unwrap_or(0.0);
        let contribution = coefficient * parts.get(*key).copied().unwrap_or_default();
        estimate += contribution;
        contributions.push(FeatureContribution {
            namespace: key.0.clone(),
            stable_id: key.1.clone(),
            display_label: feature.display_label.clone(),
            effect,
            coefficient,
            contribution,
            sample_size: fit.effects[*key].1,
            shrinkage: cfg.shrinkage,
        });
    }
    let bounded = estimate.clamp(cfg.min_rating, cfg.max_rating);
    if bounded != estimate {
        // Preserve relative signed shares when the final rating is clipped.
        let scale = (bounded - fit.mean) / (estimate - fit.mean);
        for c in &mut contributions {
            c.contribution *= scale;
        }
    }
    base.estimate = Some(bounded);
    base.contributions = contributions;
    base.status = AffinityStatus::Ready;
    base
}
