//! Paired family evaluation on one identical fold triple (#7171).

use super::super::engine::{fit, pool_fold, project_family, Fit, PooledFold, PreparedRow};
use super::super::interactions::{interaction_pairs, with_interactions};
use super::super::metrics::{fold_metrics, FoldMetrics};
use super::super::{
    AffinityConfig, BacktestStatus, FamilyBacktest, FamilyStratum, FeatureFamily, IssueReadStatus,
    Pooling, SelectedModel, StratumDimension,
};
use super::policy::{candidates, Candidate};
use super::ridge_design::RidgeDesign;
use super::solve::fit_design;
use std::collections::BTreeMap;

struct FamilyOutcome {
    family: FeatureFamily,
    pooling: Pooling,
    model: SelectedModel,
    validation: FoldMetrics,
    test: FoldMetrics,
    train_rows: usize,
    validation_rows: usize,
    test_rows: usize,
    train_feature_identities: usize,
    interaction_pairs: usize,
    strata: Vec<FamilyStratum>,
}

impl FamilyOutcome {
    fn into_report(self) -> FamilyBacktest {
        FamilyBacktest {
            family: self.family,
            status: BacktestStatus::Completed,
            pooling: self.pooling,
            selected_model: self.model,
            validation_mae: Some(self.validation.mae),
            validation_rmse: Some(self.validation.rmse),
            validation_half_step_mae: Some(self.validation.half_step_mae),
            test_mae: Some(self.test.mae),
            test_rmse: Some(self.test.rmse),
            test_half_step_mae: Some(self.test.half_step_mae),
            validation_coverage: Some(self.validation.coverage),
            test_coverage: Some(self.test.coverage),
            train_rows: self.train_rows,
            validation_rows: self.validation_rows,
            test_rows: self.test_rows,
            train_feature_identities: self.train_feature_identities,
            interaction_pairs: self.interaction_pairs,
            strata: self.strata,
        }
    }
}

/// One held-out row after pooling: rating, per-namespace pooled values and
/// whether any of its features was known to the train fit.
struct HeldOutRow<'a> {
    row: &'a PreparedRow,
    rating: f64,
    pooled: BTreeMap<String, f64>,
    known: bool,
}

impl HeldOutRow<'_> {
    fn fold(&self) -> (f64, BTreeMap<String, f64>, bool) {
        (self.rating, self.pooled.clone(), self.known)
    }
}

fn held_out<'a>(rows: &'a [PreparedRow], fit: &Fit) -> Vec<HeldOutRow<'a>> {
    rows.iter()
        .map(|row| {
            let mut pooled = BTreeMap::new();
            for namespace in &fit.namespaces {
                if let Some(value) = fit.pooling.pool(
                    row.features.keys().filter(|key| &key.0 == namespace),
                    fit,
                    |_, _| {},
                ) {
                    pooled.insert(namespace.clone(), value);
                }
            }
            HeldOutRow {
                row,
                rating: row.rating,
                pooled,
                known: row.features.keys().any(|key| fit.effects.contains_key(key)),
            }
        })
        .collect()
}

/// Aggregate held-out rows through the same metrics as the fold report.
fn aggregate(
    rows: &[&HeldOutRow<'_>],
    fit: &Fit,
    coefs: &BTreeMap<String, f64>,
    cfg: &AffinityConfig,
) -> (usize, Option<f64>, Option<f64>, f64) {
    if rows.is_empty() {
        return (0, None, None, 0.0);
    }
    let fold: PooledFold = rows.iter().map(|row| row.fold()).collect();
    let metrics = fold_metrics(&fold, fit.mean, coefs, cfg);
    (
        rows.len(),
        Some(metrics.mae),
        Some(metrics.rmse),
        metrics.coverage,
    )
}

/// Stratified held-out report (#7171): evidence availability, namespace and
/// read/unread status. Namespace entries are capped so a pathological
/// history cannot make the report unbounded.
fn strata(
    fit: &Fit,
    coefs: &BTreeMap<String, f64>,
    validation: &[PreparedRow],
    test: &[PreparedRow],
    cfg: &AffinityConfig,
) -> Vec<FamilyStratum> {
    const MAX_NAMESPACE_STRATA: usize = 24;
    let validation = held_out(validation, fit);
    let test = held_out(test, fit);
    let mut out = Vec::new();
    for (value, want_creator, want_tag) in [
        ("creator_and_tag", true, true),
        ("creator_only", true, false),
        ("tag_only", false, true),
        ("neither", false, false),
    ] {
        let matches = |row: &HeldOutRow<'_>| {
            let mut creator = false;
            let mut tag = false;
            for (key, feature) in &row.row.features {
                if fit.effects.contains_key(key) {
                    creator |= feature.origin.is_provider();
                    tag |= feature.origin.is_tag();
                }
            }
            creator == want_creator && tag == want_tag
        };
        let validation: Vec<&HeldOutRow<'_>> = validation.iter().filter(|r| matches(r)).collect();
        let test: Vec<&HeldOutRow<'_>> = test.iter().filter(|r| matches(r)).collect();
        push_stratum(
            &mut out,
            StratumDimension::EvidenceAvailability,
            value.to_string(),
            &validation,
            &test,
            fit,
            coefs,
            cfg,
        );
    }
    for namespace in fit.namespaces.iter().take(MAX_NAMESPACE_STRATA) {
        let matches = |row: &HeldOutRow<'_>| row.pooled.contains_key(namespace);
        let validation: Vec<&HeldOutRow<'_>> = validation.iter().filter(|r| matches(r)).collect();
        let test: Vec<&HeldOutRow<'_>> = test.iter().filter(|r| matches(r)).collect();
        push_stratum(
            &mut out,
            StratumDimension::Namespace,
            namespace.clone(),
            &validation,
            &test,
            fit,
            coefs,
            cfg,
        );
    }
    for status in [
        IssueReadStatus::Read,
        IssueReadStatus::Unread,
        IssueReadStatus::Unknown,
    ] {
        let matches = |row: &HeldOutRow<'_>| row.row.read_status == status;
        let validation: Vec<&HeldOutRow<'_>> = validation.iter().filter(|r| matches(r)).collect();
        let test: Vec<&HeldOutRow<'_>> = test.iter().filter(|r| matches(r)).collect();
        push_stratum(
            &mut out,
            StratumDimension::ReadStatus,
            status.label().to_string(),
            &validation,
            &test,
            fit,
            coefs,
            cfg,
        );
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn push_stratum(
    out: &mut Vec<FamilyStratum>,
    dimension: StratumDimension,
    value: String,
    validation: &[&HeldOutRow<'_>],
    test: &[&HeldOutRow<'_>],
    fit: &Fit,
    coefs: &BTreeMap<String, f64>,
    cfg: &AffinityConfig,
) {
    let (validation_rows, validation_mae, _, _) = aggregate(validation, fit, coefs, cfg);
    let (test_rows, test_mae, test_rmse, test_coverage) = aggregate(test, fit, coefs, cfg);
    if validation_rows == 0 && test_rows == 0 {
        return;
    }
    out.push(FamilyStratum {
        dimension,
        value,
        validation_rows,
        validation_mae,
        test_rows,
        test_mae,
        test_rmse,
        test_coverage,
    });
}

/// Fit one family on train, select its candidate on validation only
/// (simpler model wins ties), and score that selection on the untouched
/// test fold.
pub(super) fn evaluate_family(
    train: &[PreparedRow],
    validation: &[PreparedRow],
    test: &[PreparedRow],
    family: FeatureFamily,
    cfg: &AffinityConfig,
) -> Option<FamilyBacktest> {
    let train = project_family(train, family);
    let validation = project_family(validation, family);
    let test = project_family(test, family);
    let mut train_fit = fit(&train, cfg);
    let mut best: Option<(Candidate, Pooling, usize, FoldMetrics)> = None;
    for pooling in [Pooling::Mean, Pooling::SignedExtrema] {
        train_fit.pooling = pooling;
        let pooled_validation = pool_fold(&validation, &train_fit);
        for candidate in candidates(&train, &train_fit, family, cfg) {
            let complexity = candidate.model.complexity();
            let metrics = fold_metrics(&pooled_validation, train_fit.mean, &candidate.coefs, cfg);
            if best.as_ref().is_none_or(|(_, _, rank, best)| {
                metrics.mae < best.mae - 1e-12
                    || ((metrics.mae - best.mae).abs() <= 1e-12 && complexity < *rank)
            }) {
                best = Some((candidate, pooling, complexity, metrics));
            }
        }
    }
    let (selected, pooling, _, validation_metrics) = best?;
    train_fit.pooling = pooling;
    let test_metrics = fold_metrics(
        &pool_fold(&test, &train_fit),
        train_fit.mean,
        &selected.coefs,
        cfg,
    );
    let base_strata = strata(&train_fit, &selected.coefs, &validation, &test, cfg);
    let mut outcome = FamilyOutcome {
        family,
        pooling,
        model: selected.model,
        validation: validation_metrics,
        test: test_metrics,
        train_rows: train.len(),
        validation_rows: validation.len(),
        test_rows: test.len(),
        train_feature_identities: train_fit.effects.len(),
        interaction_pairs: 0,
        strata: base_strata,
    };
    // Creator-by-tag interactions are evaluated only for the combined family,
    // only for pairs with distinct historical support, and they replace the
    // winning candidate only when validation improves. At most a handful of
    // columns can ever be added. The augmented fit carries the base
    // candidate's validation-selected pooling, so the improvement gate
    // isolates interaction value instead of conflating it with a pooling
    // change: both sides of the comparison pool identically.
    if family == FeatureFamily::Combined {
        let pairs = interaction_pairs(&train);
        outcome.interaction_pairs = pairs.len();
        if !pairs.is_empty() {
            let train_augmented = with_interactions(&train, &pairs);
            let validation_augmented = with_interactions(&validation, &pairs);
            let test_augmented = with_interactions(&test, &pairs);
            let mut augmented_fit = fit(&train_augmented, cfg);
            augmented_fit.pooling = Pooling::Mean;
            let design =
                RidgeDesign::new(&train_augmented, &augmented_fit, &augmented_fit.namespaces);
            let coefs = fit_design(
                &design,
                &augmented_fit.namespaces,
                (0..augmented_fit.namespaces.len()).collect(),
                cfg,
            );
            let augmented_validation = fold_metrics(
                &pool_fold(&validation_augmented, &augmented_fit),
                augmented_fit.mean,
                &coefs,
                cfg,
            );
            if augmented_validation.mae < outcome.validation.mae - 1e-12 {
                let augmented_test = fold_metrics(
                    &pool_fold(&test_augmented, &augmented_fit),
                    augmented_fit.mean,
                    &coefs,
                    cfg,
                );
                let augmented_strata = strata(
                    &augmented_fit,
                    &coefs,
                    &validation_augmented,
                    &test_augmented,
                    cfg,
                );
                outcome = FamilyOutcome {
                    family,
                    pooling: Pooling::Mean,
                    model: SelectedModel::CombinedInteractionRidge,
                    validation: augmented_validation,
                    test: augmented_test,
                    train_rows: train.len(),
                    validation_rows: validation.len(),
                    test_rows: test.len(),
                    train_feature_identities: augmented_fit.effects.len(),
                    interaction_pairs: pairs.len(),
                    strata: augmented_strata,
                };
            }
        }
    }
    Some(outcome.into_report())
}
