//! Fitting and prediction engine for the affinity core (#7023 slice 1).

use super::selection::{backtest_prepared, fit_nonnegative_ridge};
use super::Pooling;
use super::{
    AffinityConfig, AffinityFeature, AffinityPrediction, AffinityStatus, FeatureContribution,
    FeatureKey, NamespaceCoefficient, RatedIssue, SelectedModel, DEFAULT_ESTIMATE,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(super) struct PreparedRow {
    pub(super) issue_id: String,
    pub(super) rating: f64,
    pub(super) rated_at: i64,
    pub(super) batch_id: Option<String>,
    pub(super) series_id: Option<String>,
    pub(super) features: BTreeMap<FeatureKey, AffinityFeature>,
}

/// Deduplicate features inside one issue (identity repeats vote once) and
/// drop features without a stable identity.
pub(super) fn dedupe_features(
    features: &[AffinityFeature],
) -> BTreeMap<FeatureKey, AffinityFeature> {
    let mut sorted: Vec<AffinityFeature> =
        features.iter().filter(|f| f.usable()).cloned().collect();
    sorted.sort();
    let mut out = BTreeMap::new();
    for feature in sorted {
        match out.entry(feature.key()) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(feature);
            }
            std::collections::btree_map::Entry::Occupied(mut slot) => {
                // One identity votes once; when duplicate sources
                // disagree about the tag assignment time, the earliest
                // assignment time wins so the as-of run hides the
                // feature earliest.
                if assignment_priority(&feature) < assignment_priority(slot.get()) {
                    slot.insert(feature);
                }
            }
        }
    }
    out
}

/// Ordering for duplicate identities: a tag-derived feature (with an
/// `assigned_at`) is constrained by that time; a provider or metadata
/// feature is always visible.
fn assignment_priority(feature: &AffinityFeature) -> (u8, i64) {
    match feature.assigned_at {
        Some(t) => (0, t),
        None => (1, 0),
    }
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

/// Apply the as-of rule to prepared history rows (#7171): a tag-derived
/// feature (one with `assigned_at` set) is visible in a row only when
/// its assignment time is not after the row's rating timestamp. The
/// retrospective run skips this filter.
pub(super) fn apply_as_of(rows: &mut [PreparedRow]) {
    for row in rows {
        row.features
            .retain(|_, feature| feature.assigned_at.map_or(true, |t| t <= row.rated_at));
    }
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
        | SelectedModel::LearnedNamespaces => {
            fit_nonnegative_ridge(rows, fit, &fit.namespaces, cfg)
        }
    }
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
    predict_affinity_impl(history, target_issue_id, target_features, config, true)
}

/// Retrospective variant of `predict_affinity`: tag-derived features
/// assigned after a row's rating timestamp stay visible (#7171).
pub fn predict_affinity_retrospective(
    history: &[RatedIssue],
    target_issue_id: &str,
    target_features: &[AffinityFeature],
    config: AffinityConfig,
) -> AffinityPrediction {
    predict_affinity_impl(history, target_issue_id, target_features, config, false)
}

fn predict_affinity_impl(
    history: &[RatedIssue],
    target_issue_id: &str,
    target_features: &[AffinityFeature],
    config: AffinityConfig,
    as_of: bool,
) -> AffinityPrediction {
    let cfg = config.sanitized();
    let (mut rows, ignored) = prepare(history, Some(target_issue_id), &cfg);
    if as_of {
        apply_as_of(&mut rows);
    }
    let target = dedupe_features(target_features);
    let backtest = backtest_prepared(&rows, &cfg);

    let mut base = AffinityPrediction {
        status: AffinityStatus::InsufficientHistory,
        estimate: None,
        personal_mean: None,
        history_rows: rows.len(),
        ignored_rows: ignored,
        matching_evidence_issues: 0,
        known_feature_count: 0,
        target_feature_count: target.len(),
        coverage: 0.0,
        matched_display_labels: Vec::new(),
        coefficients: Vec::new(),
        contributions: Vec::new(),
        selected_model: backtest.selected_model.clone(),
        backtest,
    };
    if rows.is_empty() {
        // Binding owner decision: a successful owned-target lookup always
        // has a numeric estimate; with no usable history the only legal
        // default is 3.5/5.
        base.estimate = Some(DEFAULT_ESTIMATE);
        return base;
    }

    let mut fit = fit(&rows, &cfg);
    fit.pooling = base.backtest.pooling;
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
    if !target.is_empty() {
        base.coverage = known.len() as f64 / target.len() as f64;
    }
    let known_keys: BTreeSet<&FeatureKey> = known.iter().map(|(k, _)| *k).collect();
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
