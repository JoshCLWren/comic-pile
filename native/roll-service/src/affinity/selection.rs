//! Ridge solving, candidate models and chronological backtest (#7023 slice 1).

use super::engine::{chronological, fit, pool_fold, prepare, Fit, PreparedRow};
use super::metrics::{fold_metrics, FoldMetrics};
use super::Pooling;
use super::{
    AffinityConfig, BacktestReport, BacktestStatus, RatedIssue, SelectedModel, MIN_BACKTEST_ROWS,
};

mod ridge_design;
use ridge_design::RidgeDesign;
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

struct Candidate {
    model: SelectedModel,
    coefs: BTreeMap<String, f64>,
}

/// Frozen inputs call custom content custom; the live tag adapter uses tag.
pub(super) fn semantic_coefficients(namespaces: &[String]) -> BTreeMap<String, f64> {
    namespaces
        .iter()
        .filter(|ns| {
            matches!(
                ns.as_str(),
                "character" | "team" | "story_arc" | "custom" | "tag"
            )
        })
        .map(|ns| (ns.clone(), 1.0))
        .collect()
}

/// Approved v1 policy: the five compared estimators use identical folds.
fn candidates(train: &[PreparedRow], fit: &Fit, cfg: &AffinityConfig) -> Vec<Candidate> {
    let mut out = Vec::new();
    let design = RidgeDesign::new(train, fit, &fit.namespaces);
    let combined = fit_design(
        &design,
        &fit.namespaces,
        (0..fit.namespaces.len()).collect(),
        cfg,
    );
    if fit.pooling == Pooling::Mean {
        out.push(Candidate {
            model: SelectedModel::PersonalMean,
            coefs: BTreeMap::new(),
        });
        let semantic = semantic_coefficients(&fit.namespaces);
        if !semantic.is_empty() {
            out.push(Candidate {
                model: SelectedModel::SemanticMeanEqual,
                coefs: semantic,
            });
        }
        let creators: Vec<_> = fit
            .namespaces
            .iter()
            .enumerate()
            .filter_map(|(i, ns)| ns.starts_with("creator:").then_some(i))
            .collect();
        if !creators.is_empty() {
            out.push(Candidate {
                model: SelectedModel::CreatorMeanRidge,
                coefs: fit_design(&design, &fit.namespaces, creators, cfg),
            });
        }
        out.push(Candidate {
            model: SelectedModel::CombinedMeanRidge,
            coefs: combined,
        });
    } else {
        out.push(Candidate {
            model: SelectedModel::CombinedExtremaRidge,
            coefs: combined,
        });
    }
    out
}

/// Assign whole groups (in order) to train/validation/test targeting
/// 60/20/20 of the row total, always leaving at least one group for
/// validation and one for test. Returns `(train_groups, val_groups)`
/// group counts (validation ends at `val_groups`, test takes the rest),
/// or `None` when fewer than three groups exist.
fn assign_group_counts(sizes: &[usize]) -> Option<(usize, usize)> {
    if sizes.len() < 3 {
        return None;
    }
    let total: usize = sizes.iter().sum();
    let total = total as f64;
    let mut cum = 0usize;
    let mut train_groups = sizes.len() - 2;
    for (idx, count) in sizes.iter().enumerate() {
        cum += count;
        if cum as f64 >= 0.6 * total {
            train_groups = (idx + 1).clamp(1, sizes.len() - 2);
            break;
        }
    }
    let mut cum = sizes[..train_groups].iter().sum::<usize>();
    let mut val_groups = sizes.len() - 1;
    for (idx, count) in sizes
        .iter()
        .enumerate()
        .skip(train_groups)
        .take(sizes.len() - 1 - train_groups)
    {
        cum += count;
        if cum as f64 >= 0.8 * total {
            val_groups = idx + 1;
            break;
        }
    }
    Some((train_groups, val_groups))
}

/// Chronological 60/20/20 split that never divides a `(rated_at, batch)`
/// group. Returns `(train_end, validation_end)` row indexes into the
/// chronologically sorted rows, or `None` when any section would be empty
/// or the history is below `MIN_BACKTEST_ROWS`.
pub(super) fn chronological_split(rows: &[PreparedRow]) -> Option<(usize, usize)> {
    if rows.len() < MIN_BACKTEST_ROWS {
        return None;
    }
    let mut groups: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let key = (&rows[i].rated_at, &rows[i].batch_id);
        let mut j = i + 1;
        while j < rows.len() && (&rows[j].rated_at, &rows[j].batch_id) == key {
            j += 1;
        }
        groups.push(j - i);
        i = j;
    }
    let (train_groups, val_groups) = assign_group_counts(&groups)?;
    let train_end: usize = groups[..train_groups].iter().sum();
    let val_end: usize = groups[..val_groups].iter().sum();
    if train_end == 0 || val_end <= train_end || val_end >= rows.len() {
        return None;
    }
    Some((train_end, val_end))
}

/// Grouping key for the series-grouped sensitivity split: the series
/// provenance when present, otherwise the single issue (singleton
/// groups can never straddle either).
fn series_group_key(row: &PreparedRow) -> String {
    match &row.series_id {
        Some(series) if !series.trim().is_empty() => format!("series:{series}"),
        _ => format!("issue:{}", row.issue_id),
    }
}

/// Series-grouped 60/20/20 split (#7023 slice 4): whole series are
/// assigned to exactly one fold, ordered by each series' first rating
/// (then key, deterministically), targeting the same row proportions
/// as the chronological split. Rows inside each fold keep
/// chronological order. `None` when the history is below
/// `MIN_BACKTEST_ROWS` or fewer than three series groups exist.
pub(super) fn series_grouped_split(
    rows: &[PreparedRow],
) -> Option<(Vec<PreparedRow>, Vec<PreparedRow>, Vec<PreparedRow>)> {
    if rows.len() < MIN_BACKTEST_ROWS {
        return None;
    }
    let ordered = chronological(rows);
    let mut first_seen: Vec<(i64, String)> = Vec::new();
    let mut sizes: BTreeMap<String, usize> = BTreeMap::new();
    for row in &ordered {
        let key = series_group_key(row);
        if !sizes.contains_key(&key) {
            first_seen.push((row.rated_at, key.clone()));
        }
        *sizes.entry(key).or_insert(0) += 1;
    }
    if sizes.len() < 3 {
        return None;
    }
    first_seen.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let ordered_sizes: Vec<usize> = first_seen.iter().map(|(_, k)| sizes[k]).collect();
    let (train_groups, val_groups) = assign_group_counts(&ordered_sizes)?;
    let fold_of: BTreeMap<String, usize> = first_seen
        .iter()
        .enumerate()
        .map(|(i, (_, k))| {
            let fold = if i < train_groups {
                0
            } else if i < val_groups {
                1
            } else {
                2
            };
            (k.clone(), fold)
        })
        .collect();
    let mut folds: Vec<Vec<PreparedRow>> = vec![Vec::new(), Vec::new(), Vec::new()];
    for row in ordered {
        folds[fold_of[&series_group_key(&row)]].push(row);
    }
    if folds.iter().any(Vec::is_empty) {
        return None;
    }
    let mut iter = folds.into_iter();
    Some((iter.next()?, iter.next()?, iter.next()?))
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
