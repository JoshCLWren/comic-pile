use super::super::engine::{pooled_map, Fit, PreparedRow};

/// Pool each row once and accumulate each normal-equation cell in row
/// order. Active sets and single-namespace candidates use submatrices of
/// the same equations, without changing the solver's arithmetic order.
pub(super) struct RidgeDesign {
    pub(super) a: Vec<Vec<f64>>,
    pub(super) b: Vec<f64>,
}

impl RidgeDesign {
    pub(super) fn new(rows: &[PreparedRow], fit: &Fit, namespaces: &[String]) -> Self {
        let n = namespaces.len();
        let mut a = vec![vec![0.0; n]; n];
        let mut b = vec![0.0; n];
        for row in rows {
            let pooled = pooled_map(row, fit, namespaces);
            let y = row.rating - fit.mean;
            let xs: Vec<_> = namespaces
                .iter()
                .map(|ns| pooled.get(ns).copied().unwrap_or(0.0))
                .collect();
            for (i, &x) in xs.iter().enumerate() {
                b[i] += x * y;
                for (j, &x2) in xs.iter().enumerate() {
                    a[i][j] += x * x2;
                }
            }
        }
        Self { a, b }
    }
}
