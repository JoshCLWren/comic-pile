//! Ridge solving, candidate models and chronological backtest (#7023 slice 1),
//! including the paired feature-family comparison (#7171).

use super::engine::{chronological, fit, prepare, project_timing, Fit, PreparedRow};
use super::Pooling;
use super::{
    AffinityConfig, BacktestReport, BacktestStatus, ConfoundingReport, FamilyBacktest,
    FamilyComparison, FeatureFamily, RatedIssue, SelectedModel, TagTiming, MIN_BACKTEST_ROWS,
};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

mod evaluate;
mod policy;
mod ridge_design;
mod solve;
mod splits;
use evaluate::evaluate_family;
pub(super) use policy::semantic_coefficients;
pub(super) use solve::fit_nonnegative_ridge;
use splits::series_group_key;
pub(in crate::affinity) use splits::{chronological_split, series_grouped_split};

/// Deterministic family order: validation MAE, then parsimony so a tag model
/// must strictly beat the simpler alternatives.
fn family_order(a: &FamilyBacktest, b: &FamilyBacktest) -> Ordering {
    let left = a.validation_mae.unwrap_or(f64::INFINITY);
    let right = b.validation_mae.unwrap_or(f64::INFINITY);
    left.total_cmp(&right)
        .then(a.family.parsimony_rank().cmp(&b.family.parsimony_rank()))
}

fn selected_entry(comparison: &FamilyComparison) -> Option<&FamilyBacktest> {
    comparison
        .families
        .iter()
        .find(|entry| entry.family == comparison.selected_family)
}

/// Compare every feature family on the same three folds. Timing projection
/// never moves rows between folds: it only removes tag features a rating
/// could not have seen.
fn compare_families(
    train: &[PreparedRow],
    validation: &[PreparedRow],
    test: &[PreparedRow],
    timing: TagTiming,
    cfg: &AffinityConfig,
) -> FamilyComparison {
    let train = project_timing(train, timing);
    let validation = project_timing(validation, timing);
    let test = project_timing(test, timing);
    let families: Vec<FamilyBacktest> = FeatureFamily::ALL
        .iter()
        .filter_map(|&family| evaluate_family(&train, &validation, &test, family, cfg))
        .collect();
    let Some(selected) = families.iter().min_by(|a, b| family_order(a, b)) else {
        return FamilyComparison::insufficient(timing);
    };
    FamilyComparison {
        timing,
        status: BacktestStatus::Completed,
        selected_family: selected.family,
        families,
    }
}

struct OutcomeFields {
    pooling: Pooling,
    status: BacktestStatus,
    model: SelectedModel,
    family: FeatureFamily,
    validation_mae: Option<f64>,
    validation_rmse: Option<f64>,
    validation_half_step_mae: Option<f64>,
    test_mae: Option<f64>,
    test_rmse: Option<f64>,
    test_half_step_mae: Option<f64>,
    validation_coverage: Option<f64>,
    test_coverage: Option<f64>,
    train_rows: usize,
    validation_rows: usize,
    test_rows: usize,
}

impl OutcomeFields {
    fn from_comparison(comparison: &FamilyComparison) -> Self {
        match selected_entry(comparison) {
            Some(outcome) => Self {
                pooling: outcome.pooling,
                status: BacktestStatus::Completed,
                model: outcome.selected_model.clone(),
                family: outcome.family,
                validation_mae: outcome.validation_mae,
                validation_rmse: outcome.validation_rmse,
                validation_half_step_mae: outcome.validation_half_step_mae,
                test_mae: outcome.test_mae,
                test_rmse: outcome.test_rmse,
                test_half_step_mae: outcome.test_half_step_mae,
                validation_coverage: outcome.validation_coverage,
                test_coverage: outcome.test_coverage,
                train_rows: outcome.train_rows,
                validation_rows: outcome.validation_rows,
                test_rows: outcome.test_rows,
            },
            None => Self {
                pooling: Pooling::Mean,
                status: BacktestStatus::InsufficientHistory,
                model: SelectedModel::FallbackEqualNamespaces,
                family: FeatureFamily::Combined,
                validation_mae: None,
                validation_rmse: None,
                validation_half_step_mae: None,
                test_mae: None,
                test_rmse: None,
                test_half_step_mae: None,
                validation_coverage: None,
                test_coverage: None,
                train_rows: 0,
                validation_rows: 0,
                test_rows: 0,
            },
        }
    }
}

/// Where correlated runs or tag/creator overlap could confound the held-out
/// numbers (#7171). Series that straddle chronological folds inflate the
/// chronological error optimistically; identities shared by tags and
/// creator metadata blur which source earned the signal.
fn confounding_report(
    ordered: &[PreparedRow],
    train_end: usize,
    val_end: usize,
    cfg: &AffinityConfig,
    chronological: &FamilyComparison,
    grouped: &FamilyComparison,
) -> ConfoundingReport {
    let fold_of = |index: usize| {
        if index < train_end {
            0
        } else if index < val_end {
            1
        } else {
            2
        }
    };
    let mut series_folds: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut series_rows: BTreeMap<String, usize> = BTreeMap::new();
    for (index, row) in ordered.iter().enumerate() {
        let key = series_group_key(row);
        series_folds
            .entry(key.clone())
            .or_default()
            .insert(fold_of(index));
        *series_rows.entry(key).or_insert(0) += 1;
    }
    let straddling: Vec<&String> = series_folds
        .iter()
        .filter(|(_, folds)| folds.len() > 1)
        .map(|(key, _)| key)
        .collect();
    let straddling_rows = straddling.iter().map(|key| series_rows[*key]).sum();
    let fit_all = fit(&ordered[..train_end], cfg);
    let held_out = &ordered[train_end..];
    let overlap = held_out
        .iter()
        .filter(|row| {
            let mut creator = false;
            let mut tag = false;
            for key in row.features.keys() {
                if !fit_all.effects.contains_key(key) {
                    continue;
                }
                let origin = row.features[key].origin;
                creator |= origin.is_provider();
                tag |= origin.is_tag();
            }
            creator && tag
        })
        .count();
    let merged_identity_features = ordered
        .iter()
        .flat_map(|row| row.features.values())
        .filter(|feature| feature.origin.is_provider() && feature.origin.is_tag())
        .map(|feature| feature.key())
        .collect::<BTreeSet<_>>()
        .len();
    // Use the chronologically-selected family consistently across both
    // comparisons so the gap isolates series-grouped sensitivity rather than
    // conflating it with a different model choice on grouped folds.
    let gap = selected_entry(chronological).and_then(|selected| {
        let chronological_mae = selected.test_mae?;
        let grouped_mae = grouped
            .families
            .iter()
            .find(|entry| entry.family == selected.family)
            .and_then(|entry| entry.test_mae)?;
        Some(grouped_mae - chronological_mae)
    });
    ConfoundingReport {
        straddling_series: straddling.len(),
        straddling_rows,
        held_out_rows: held_out.len(),
        held_out_rows_with_creator_and_tag_evidence: overlap,
        merged_identity_features,
        series_grouped_minus_chronological_test_mae: gap,
    }
}

pub(super) fn backtest_prepared(rows: &[PreparedRow], cfg: &AffinityConfig) -> BacktestReport {
    let usable = rows.len();
    let insufficient = || FamilyComparison::insufficient(TagTiming::Retrospective);
    let mut confounding = ConfoundingReport {
        straddling_series: 0,
        straddling_rows: 0,
        held_out_rows: 0,
        held_out_rows_with_creator_and_tag_evidence: 0,
        merged_identity_features: rows
            .iter()
            .flat_map(|row| row.features.values())
            .filter(|feature| feature.origin.is_provider() && feature.origin.is_tag())
            .map(|feature| feature.key())
            .collect::<BTreeSet<_>>()
            .len(),
        series_grouped_minus_chronological_test_mae: None,
    };
    let grouped = if usable < MIN_BACKTEST_ROWS {
        insufficient()
    } else {
        series_grouped_split(rows)
            .map(|(train, validation, test)| {
                compare_families(&train, &validation, &test, TagTiming::Retrospective, cfg)
            })
            .unwrap_or_else(insufficient)
    };
    let (retrospective, as_of_rating) = if usable < MIN_BACKTEST_ROWS {
        (
            insufficient(),
            FamilyComparison::insufficient(TagTiming::AsOfRating),
        )
    } else {
        let ordered = chronological(rows);
        match chronological_split(&ordered) {
            Some((train_end, val_end)) => {
                let train = &ordered[..train_end];
                let validation = &ordered[train_end..val_end];
                let test = &ordered[val_end..];
                let retrospective =
                    compare_families(train, validation, test, TagTiming::Retrospective, cfg);
                // Without a single tag timestamp the as-of projection is the
                // identity, so reuse the paired result under its own label
                // instead of paying for an identical second comparison.
                let has_tag_timestamps = train
                    .iter()
                    .chain(validation)
                    .chain(test)
                    .any(|row| row.features.values().any(|f| f.assigned_at.is_some()));
                let as_of_rating = if has_tag_timestamps {
                    compare_families(train, validation, test, TagTiming::AsOfRating, cfg)
                } else {
                    FamilyComparison {
                        timing: TagTiming::AsOfRating,
                        ..retrospective.clone()
                    }
                };
                confounding =
                    confounding_report(&ordered, train_end, val_end, cfg, &retrospective, &grouped);
                (retrospective, as_of_rating)
            }
            None => (
                insufficient(),
                FamilyComparison::insufficient(TagTiming::AsOfRating),
            ),
        }
    };
    let c = OutcomeFields::from_comparison(&retrospective);
    let g = OutcomeFields::from_comparison(&grouped);
    BacktestReport {
        pooling: c.pooling,
        series_grouped_pooling: g.pooling,
        status: c.status,
        selected_model: c.model,
        selected_family: c.family,
        validation_mae: c.validation_mae,
        validation_rmse: c.validation_rmse,
        validation_half_step_mae: c.validation_half_step_mae,
        test_mae: c.test_mae,
        test_rmse: c.test_rmse,
        test_half_step_mae: c.test_half_step_mae,
        validation_coverage: c.validation_coverage,
        test_coverage: c.test_coverage,
        train_rows: c.train_rows,
        validation_rows: c.validation_rows,
        test_rows: c.test_rows,
        usable_rows: usable,
        retrospective,
        as_of_rating,
        series_grouped_status: g.status,
        series_grouped_model: g.model,
        series_grouped_selected_family: g.family,
        series_grouped_validation_mae: g.validation_mae,
        series_grouped_validation_rmse: g.validation_rmse,
        series_grouped_validation_half_step_mae: g.validation_half_step_mae,
        series_grouped_test_mae: g.test_mae,
        series_grouped_test_rmse: g.test_rmse,
        series_grouped_test_half_step_mae: g.test_half_step_mae,
        series_grouped_validation_coverage: g.validation_coverage,
        series_grouped_test_coverage: g.test_coverage,
        series_grouped_train_rows: g.train_rows,
        series_grouped_validation_rows: g.validation_rows,
        series_grouped_test_rows: g.test_rows,
        series_grouped_families: grouped,
        confounding,
    }
}

/// Reproducible read-only backtest over one reader's history: chronological
/// groups, model selected on validation only, test error reported for the
/// selected model fitted on train and never tuned against.
pub fn affinity_backtest(history: &[RatedIssue], config: AffinityConfig) -> BacktestReport {
    let cfg = config.sanitized();
    let (rows, _ignored) = prepare(history, None, &cfg);
    backtest_prepared(&rows, &cfg)
}
