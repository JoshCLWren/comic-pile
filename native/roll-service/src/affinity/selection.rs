//! Ridge solving, candidate models and chronological backtest (#7023 slice 1).

use super::engine::{chronological, errors, fit, pooled_map, prepare, Fit, PreparedRow};
use super::{
    AffinityConfig, BacktestReport, BacktestStatus, RatedIssue, SelectedModel, MIN_BACKTEST_ROWS,
};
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
    let mut active: Vec<usize> = (0..namespaces.len()).collect();
    let mut coefs: Vec<f64> = vec![0.0; namespaces.len()];
    loop {
        if active.is_empty() {
            break;
        }
        let k = active.len();
        let mut a = vec![vec![0.0; k]; k];
        let mut b = vec![0.0; k];
        for row in rows {
            let pooled = pooled_map(row, fit);
            let y = row.rating - fit.mean;
            let xs: Vec<f64> = active
                .iter()
                .map(|&i| pooled.get(&namespaces[i]).copied().unwrap_or(0.0))
                .collect();
            for (i, &x) in xs.iter().enumerate() {
                b[i] += x * y;
                for (j, &x2) in xs.iter().enumerate() {
                    a[i][j] += x * x2;
                }
            }
        }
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
    namespaces
        .iter()
        .zip(coefs)
        .map(|(ns, c)| (ns.clone(), if c > 0.0 { c } else { 0.0 }))
        .collect()
}

struct Candidate {
    model: SelectedModel,
    coefs: BTreeMap<String, f64>,
}

/// Candidate set in tie-break preference order (simpler first): personal
/// mean, equal namespaces, each single namespace, learned namespaces.
fn candidates(train: &[PreparedRow], fit: &Fit, cfg: &AffinityConfig) -> Vec<Candidate> {
    let mut out = vec![Candidate {
        model: SelectedModel::PersonalMean,
        coefs: BTreeMap::new(),
    }];
    out.push(Candidate {
        model: SelectedModel::EqualNamespaces,
        coefs: fit.namespaces.iter().map(|ns| (ns.clone(), 1.0)).collect(),
    });
    for ns in &fit.namespaces {
        out.push(Candidate {
            model: SelectedModel::SingleNamespace(ns.clone()),
            coefs: fit_nonnegative_ridge(train, fit, std::slice::from_ref(ns), cfg),
        });
    }
    out.push(Candidate {
        model: SelectedModel::LearnedNamespaces,
        coefs: fit_nonnegative_ridge(train, fit, &fit.namespaces, cfg),
    });
    out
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
    if groups.len() < 3 {
        return None;
    }
    let total = rows.len() as f64;
    let mut cum = 0usize;
    let mut train_groups = groups.len() - 2;
    for (idx, count) in groups.iter().enumerate() {
        cum += count;
        if cum as f64 >= 0.6 * total {
            train_groups = (idx + 1).clamp(1, groups.len() - 2);
            break;
        }
    }
    let mut cum = groups[..train_groups].iter().sum::<usize>();
    let mut val_groups = groups.len() - 1;
    for (idx, count) in groups
        .iter()
        .enumerate()
        .skip(train_groups)
        .take(groups.len() - 1 - train_groups)
    {
        cum += count;
        if cum as f64 >= 0.8 * total {
            val_groups = idx + 1;
            break;
        }
    }
    let train_end: usize = groups[..train_groups].iter().sum();
    let val_end: usize = groups[..val_groups].iter().sum();
    if train_end == 0 || val_end <= train_end || val_end >= rows.len() {
        return None;
    }
    Some((train_end, val_end))
}

pub(super) fn backtest_prepared(rows: &[PreparedRow], cfg: &AffinityConfig) -> BacktestReport {
    let usable = rows.len();
    let insufficient = |selected: SelectedModel| BacktestReport {
        status: BacktestStatus::InsufficientHistory,
        selected_model: selected,
        validation_mae: None,
        validation_rmse: None,
        test_mae: None,
        test_rmse: None,
        train_rows: 0,
        validation_rows: 0,
        test_rows: 0,
        usable_rows: usable,
    };
    if usable < MIN_BACKTEST_ROWS {
        return insufficient(SelectedModel::FallbackEqualNamespaces);
    }
    let ordered = chronological(rows);
    let Some((train_end, val_end)) = chronological_split(&ordered) else {
        return insufficient(SelectedModel::FallbackEqualNamespaces);
    };
    let (train, validation, test) = (
        &ordered[..train_end],
        &ordered[train_end..val_end],
        &ordered[val_end..],
    );
    let train_fit = fit(train, cfg);
    let mut best: Option<(Candidate, f64, f64)> = None;
    for candidate in candidates(train, &train_fit, cfg) {
        let (mae, rmse) = errors(validation, &train_fit, &candidate.coefs, cfg);
        match &best {
            Some((_, best_mae, _)) if mae >= *best_mae - 1e-12 => {}
            _ => best = Some((candidate, mae, rmse)),
        }
    }
    let (selected, validation_mae, validation_rmse) = match best {
        Some((c, mae, rmse)) => (c, mae, rmse),
        None => {
            return insufficient(SelectedModel::FallbackEqualNamespaces);
        }
    };
    let (test_mae, test_rmse) = errors(test, &train_fit, &selected.coefs, cfg);
    BacktestReport {
        status: BacktestStatus::Completed,
        selected_model: selected.model,
        validation_mae: Some(validation_mae),
        validation_rmse: Some(validation_rmse),
        test_mae: Some(test_mae),
        test_rmse: Some(test_rmse),
        train_rows: train.len(),
        validation_rows: validation.len(),
        test_rows: test.len(),
        usable_rows: usable,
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
