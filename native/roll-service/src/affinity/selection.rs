//! Ridge solving, candidate models and chronological backtest (#7023 slice 1).

use super::engine::{apply_as_of, chronological, fit, pool_fold, prepare, Fit, PreparedRow};
use super::metrics::{fold_metrics, FoldMetrics};
use super::Pooling;
use super::{
    AffinityConfig, AFFINITY_FAMILIES, AffinityFamily, BacktestReport, BacktestStatus, FamilyReport,
    RatedIssue, SelectedModel, MIN_BACKTEST_ROWS,
};

mod policy;
mod ridge_design;
mod splits;
pub(super) use policy::semantic_coefficients;
use policy::{candidates, Candidate};
use ridge_design::RidgeDesign;
pub(super) use splits::{chronological_split, series_grouped_split};
use std::collections::BTreeMap;

/// Solve `A x = b` by Gauss-Jordan with partial pivoting. Columns without
/// a usable pivot stay 0 (singular directions get no coefficient).
fn solve(a: &[Vec<f64>], b: &[f64]) -> Vec<f64> {
    let n = b.len();
    if n == 0 {
        return Vec::new();
    }
    let mut m: Vec<Vec<f64>> = a
        .iter()
        .zip(b)
        .map(|(row, rhs)| {
            let mut r = row.clone();
            r.push(*rhs);
            r
        })
        .collect();
    let mut pivot_row_for_col: Vec<Option<usize>> = vec![None; n];
    let mut next_row = 0usize;
    for col in 0..n {
        let mut best: Option<usize> = None;
        let mut best_val = 1e-12f64;
        for (r, row) in m.iter().enumerate().skip(next_row) {
            if row[col].abs() > best_val {
                best_val = row[col].abs();
                best = Some(r);
            }
        }
        let Some(pivot) = best else { continue };
        m.swap(pivot, next_row);
        let pivot_val = m[next_row][col];
        for v in &mut m[next_row] {
            *v /= pivot_val;
        }
        let pivot_row = m[next_row].clone();
        for (r, row) in m.iter_mut().enumerate() {
            if r != next_row && row[col] != 0.0 {
                let factor = row[col];
                for (dst, src) in row[col..].iter_mut().zip(&pivot_row[col..]) {
                    *dst -= *src * factor;
                }
            }
        }
        pivot_row_for_col[col] = Some(next_row);
        next_row += 1;
        if next_row == n {
            break;
        }
    }
    (0..n)
        .map(|col| {
            pivot_row_for_col[col]
                .map(|r| m[r][n])
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
        })
        .collect()
}

/// Nonnegative ridge regression via an active set: solve, drop every
/// negative coefficient to zero, resolve, repeat. Missing pooled values
/// enter the design matrix as neutral 0 (no evidence contributes nothing
/// to either side of the normal equations).
pub(super) fn fit_nonnegative_ridge(
    rows: &[PreparedRow],
    fit: &Fit,
    namespaces: &[String],
    cfg: &AffinityConfig,
) -> BTreeMap<String, f64> {
    let design = RidgeDesign::new(rows, fit, namespaces);
    fit_design(&design, namespaces, (0..namespaces.len()).collect(), cfg)
}

fn fit_design(
    design: &RidgeDesign,
    namespaces: &[String],
    mut active: Vec<usize>,
    cfg: &AffinityConfig,
) -> BTreeMap<String, f64> {
    let included = active.clone();
    let mut coefs = vec![0.0; namespaces.len()];
    while !active.is_empty() {
        let k = active.len();
        let mut a: Vec<Vec<_>> = active
            .iter()
            .map(|&i| active.iter().map(|&j| design.a[i][j]).collect())
            .collect();
        let b: Vec<_> = active.iter().map(|&i| design.b[i]).collect();
        for (i, row) in a.iter_mut().enumerate() {
            row[i] += cfg.ridge;
        }
        let solved = solve(&a, &b);
        let mut next_active = Vec::with_capacity(k);
        let mut dropped = false;
        for (pos, &idx) in active.iter().enumerate() {
            if solved[pos] < 0.0 {
                coefs[idx] = 0.0;
                dropped = true;
            } else {
                coefs[idx] = solved[pos];
                next_active.push(idx);
            }
        }
        active = next_active;
        if !dropped {
            break;
        }
    }
    included
        .into_iter()
        .map(|i| {
            (
                namespaces[i].clone(),
                if coefs[i] > 0.0 { coefs[i] } else { 0.0 },
            )
        })
        .collect()
}

/// Assign whole groups (in order) to train/validation/test targeting
/// Restrict one prepared row to the evidence of one family: features
/// whose namespace the family does not allow are dropped. The row
/// itself (rating, timestamp, identity) stays, so every family sees
/// the identical fold partition.
fn restrict_row(row: &PreparedRow, family: AffinityFamily) -> PreparedRow {
    let mut out = row.clone();
    out.features
        .retain(|_, feature| family.allows_namespace(&feature.namespace));
    out
}

/// Convert one family's `SplitOutcome` into a `FamilyReport`.
fn family_report_from_outcome(family: AffinityFamily, outcome: Option<SplitOutcome>) -> FamilyReport {
    let fields: OutcomeFields = outcome.into();
    FamilyReport {
        family,
        status: fields.status,
        model: fields.model,
        validation_mae: fields.validation_mae,
        validation_rmse: fields.validation_rmse,
        validation_half_step_mae: fields.validation_half_step_mae,
        test_mae: fields.test_mae,
        test_rmse: fields.test_rmse,
        test_half_step_mae: fields.test_half_step_mae,
        validation_coverage: fields.validation_coverage,
        test_coverage: fields.test_coverage,
        train_rows: fields.train_rows,
        validation_rows: fields.validation_rows,
        test_rows: fields.test_rows,
    }
}

/// Per-family comparison on identical chronological folds (#7171):
/// every family is evaluated over the same train/validation/test row
/// partition, restricted to its own evidence. Selection happens on
/// each family's validation only; the reported test metrics are the
/// untouched test error of that selection.
pub(super) fn family_reports(rows: &[PreparedRow], cfg: &AffinityConfig) -> Vec<FamilyReport> {
    let ordered = chronological(rows);
    let Some((train_end, val_end)) = chronological_split(&ordered) else {
        return AFFINITY_FAMILIES
            .iter()
            .map(|family| FamilyReport::insufficient(*family))
            .collect();
    };
    let mut out = Vec::with_capacity(AFFINITY_FAMILIES.len());
    for family in AFFINITY_FAMILIES {
        let train: Vec<PreparedRow> = ordered[..train_end]
            .iter()
            .map(|row| restrict_row(row, family))
            .collect();
        let validation: Vec<PreparedRow> = ordered[train_end..val_end]
            .iter()
            .map(|row| restrict_row(row, family))
            .collect();
        let test: Vec<PreparedRow> = ordered[val_end..]
            .iter()
            .map(|row| restrict_row(row, family))
            .collect();
        let outcome = evaluate_split(&train, &validation, &test, cfg);
        out.push(family_report_from_outcome(family, outcome));
    }
    out
}

struct SplitOutcome {
    pooling: Pooling,
    model: SelectedModel,
    validation: FoldMetrics,
    test: FoldMetrics,
    train_rows: usize,
    validation_rows: usize,
    test_rows: usize,
}

/// Fit effects on train, select the candidate on validation only
/// (simpler model wins ties), and score that selection on the
/// untouched test fold.
fn evaluate_split(
    train: &[PreparedRow],
    validation: &[PreparedRow],
    test: &[PreparedRow],
    cfg: &AffinityConfig,
) -> Option<SplitOutcome> {
    let mut train_fit = fit(train, cfg);
    let mut best: Option<(Candidate, Pooling, usize, FoldMetrics)> = None;
    for pooling in [Pooling::Mean, Pooling::SignedExtrema] {
        train_fit.pooling = pooling;
        let pooled_validation = pool_fold(validation, &train_fit);
        for candidate in candidates(train, &train_fit, cfg) {
            let complexity = match candidate.model {
                SelectedModel::PersonalMean => 0,
                SelectedModel::SemanticMeanEqual
                | SelectedModel::EqualNamespaces
                | SelectedModel::FallbackEqualNamespaces => 1,
                SelectedModel::SingleNamespace(_) => 2,
                SelectedModel::CreatorMeanRidge
                | SelectedModel::LearnedNamespaces
                | SelectedModel::CombinedMeanRidge
                | SelectedModel::CombinedExtremaRidge => 3,
            };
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
        &pool_fold(test, &train_fit),
        train_fit.mean,
        &selected.coefs,
        cfg,
    );
    Some(SplitOutcome {
        pooling,
        model: selected.model,
        validation: validation_metrics,
        test: test_metrics,
        train_rows: train.len(),
        validation_rows: validation.len(),
        test_rows: test.len(),
    })
}

struct OutcomeFields {
    pooling: Pooling,
    status: BacktestStatus,
    model: SelectedModel,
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

impl From<Option<SplitOutcome>> for OutcomeFields {
    fn from(outcome: Option<SplitOutcome>) -> Self {
        match outcome {
            Some(o) => Self {
                pooling: o.pooling,
                status: BacktestStatus::Completed,
                model: o.model,
                validation_mae: Some(o.validation.mae),
                validation_rmse: Some(o.validation.rmse),
                validation_half_step_mae: Some(o.validation.half_step_mae),
                test_mae: Some(o.test.mae),
                test_rmse: Some(o.test.rmse),
                test_half_step_mae: Some(o.test.half_step_mae),
                validation_coverage: Some(o.validation.coverage),
                test_coverage: Some(o.test.coverage),
                train_rows: o.train_rows,
                validation_rows: o.validation_rows,
                test_rows: o.test_rows,
            },
            None => Self {
                pooling: Pooling::Mean,
                status: BacktestStatus::InsufficientHistory,
                model: SelectedModel::FallbackEqualNamespaces,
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

pub(super) fn backtest_prepared(rows: &[PreparedRow], cfg: &AffinityConfig) -> BacktestReport {
    let usable = rows.len();
    let chronological_outcome = if usable < MIN_BACKTEST_ROWS {
        None
    } else {
        let ordered = chronological(rows);
        chronological_split(&ordered).and_then(|(train_end, val_end)| {
            evaluate_split(
                &ordered[..train_end],
                &ordered[train_end..val_end],
                &ordered[val_end..],
                cfg,
            )
        })
    };
    let grouped_outcome = if usable < MIN_BACKTEST_ROWS {
        None
    } else {
        series_grouped_split(rows)
            .and_then(|(train, validation, test)| evaluate_split(&train, &validation, &test, cfg))
    };
    let c = OutcomeFields::from(chronological_outcome);
    let g = OutcomeFields::from(grouped_outcome);
    let families = family_reports(rows, cfg);
    BacktestReport {
        pooling: c.pooling,
        series_grouped_pooling: g.pooling,
        status: c.status,
        selected_model: c.model,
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
        series_grouped_status: g.status,
        series_grouped_model: g.model,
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
        families,
        retrospective: false,
    }
}

/// Reproducible read-only backtest over one reader's history: chronological
/// groups, model selected on validation only, test error reported for the
/// selected model fitted on train and never tuned against.
///
/// The default run is the as-of variant: tag-derived features whose tag
/// was assigned after a row's rating timestamp are hidden for that row.
pub fn affinity_backtest(history: &[RatedIssue], config: AffinityConfig) -> BacktestReport {
    let cfg = config.sanitized();
    let (mut rows, _ignored) = prepare(history, None, &cfg);
    apply_as_of(&mut rows);
    let mut report = backtest_prepared(&rows, &cfg);
    report.retrospective = false;
    report
}

/// Retrospective variant of `affinity_backtest`: every tag assignment is
/// visible, so a tag assigned after a rating leaks into that rating's
/// fold. The report is labelled `retrospective`.
pub fn affinity_backtest_retrospective(
    history: &[RatedIssue],
    config: AffinityConfig,
) -> BacktestReport {
    let cfg = config.sanitized();
    let (rows, _ignored) = prepare(history, None, &cfg);
    let mut report = backtest_prepared(&rows, &cfg);
    report.retrospective = true;
    report
}
