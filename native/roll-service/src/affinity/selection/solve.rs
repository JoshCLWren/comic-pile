//! Ridge solving for the affinity candidate designs.

use super::super::engine::{Fit, PreparedRow};
use super::super::AffinityConfig;
use super::ridge_design::RidgeDesign;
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
        // not-pagination: advances the pivot row in elimination, not a page.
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
pub(crate) fn fit_nonnegative_ridge(
    rows: &[PreparedRow],
    fit: &Fit,
    namespaces: &[String],
    cfg: &AffinityConfig,
) -> BTreeMap<String, f64> {
    let design = RidgeDesign::new(rows, fit, namespaces);
    fit_design(&design, namespaces, (0..namespaces.len()).collect(), cfg)
}

pub(crate) fn fit_design(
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
