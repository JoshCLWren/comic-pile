//! Held-out error and coverage metrics for the affinity backtest.

use super::engine::PooledFold;
use super::AffinityConfig;
use std::collections::BTreeMap;

/// Display rounding for legal ratings: nearest 0.5, deterministic half-up.
/// Continuous estimates stay unrounded internally; this is only used for
/// the half-step held-out error report.
pub(super) fn round_half_step(value: f64) -> f64 {
    ((value * 2.0 + 0.5).floor() / 2.0).clamp(super::MIN_RATING, super::MAX_RATING)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct FoldMetrics {
    pub(super) mae: f64,
    pub(super) rmse: f64,
    pub(super) half_step_mae: f64,
    pub(super) coverage: f64,
}

pub(super) fn fold_metrics(
    rows: &PooledFold,
    mean: f64,
    coefs: &BTreeMap<String, f64>,
    cfg: &AffinityConfig,
) -> FoldMetrics {
    if rows.is_empty() {
        return FoldMetrics {
            mae: 0.0,
            rmse: 0.0,
            half_step_mae: 0.0,
            coverage: 0.0,
        };
    }
    let mut abs = 0.0;
    let mut sq = 0.0;
    let mut half_abs = 0.0;
    let mut covered = 0usize;
    for (rating, pooled, feature_known) in rows {
        let mut estimate = mean;
        for (namespace, value) in pooled {
            if let Some(coefficient) = coefs.get(namespace) {
                estimate += coefficient * value;
            }
        }
        let prediction = estimate.clamp(cfg.min_rating, cfg.max_rating);
        let err = prediction - rating;
        abs += err.abs();
        sq += err * err;
        half_abs += (round_half_step(prediction) - round_half_step(*rating)).abs();
        // Coverage is data availability, not model selection: a train-known
        // creator stays covered even when TopPositive/TopNegative or signed
        // extrema filter its effect out of this fold's pooled map. Missing
        // namespaces stay absent, never zero.
        if *feature_known {
            covered += 1;
        }
    }
    let n = rows.len() as f64;
    FoldMetrics {
        mae: abs / n,
        rmse: (sq / n).sqrt(),
        half_step_mae: half_abs / n,
        coverage: covered as f64 / n,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::affinity::engine::{fit, pool_fold, prepare};
    use crate::affinity::{
        affinity_backtest, AffinityFeature, BacktestStatus, FeatureFamily, Pooling, RatedIssue,
    };

    fn feat(namespace: &str, stable_id: &str) -> AffinityFeature {
        AffinityFeature::new(namespace, stable_id, stable_id, "test")
    }

    fn row(issue: &str, rating: f64, t: i64, features: Vec<AffinityFeature>) -> RatedIssue {
        RatedIssue {
            issue_id: issue.to_string(),
            rating,
            rated_at: t,
            batch_id: None,
            series_id: None,
            read_status: crate::affinity::IssueReadStatus::Unknown,
            features,
        }
    }

    #[test]
    fn backtest_reports_half_step_error_and_unseen_feature_coverage() {
        // 15 rows split 9/3/3. Validation rows carry a feature unseen in train
        // (zero coverage); test rows carry the train feature (full coverage).
        let mut history = Vec::new();
        for t in 0..15i64 {
            let (rating, feature) = match t {
                0..=8 => (4.0, "known"),
                9..=11 => (1.0, "unseen"),
                _ => (4.0, "known"),
            };
            history.push(row(
                &format!("i{t}"),
                rating,
                t,
                vec![feat("creator:writer", feature)],
            ));
        }
        let cfg = AffinityConfig {
            shrinkage: 2.0,
            ridge: 1.0,
            ..AffinityConfig::default()
        };
        let report = affinity_backtest(&history, cfg);
        assert_eq!(report.status, BacktestStatus::Completed);
        assert_eq!(report.train_rows, 9);
        assert_eq!(report.validation_rows, 3);
        assert_eq!(report.test_rows, 3);
        // No held-out row carries a train-known feature on validation, so
        // every family ties on validation MAE; the feature family that
        // explains the test rows wins over the mean-only baseline.
        assert_eq!(report.selected_family, FeatureFamily::CreatorOnly);
        assert_eq!(report.validation_coverage, Some(0.0));
        assert_eq!(report.test_coverage, Some(1.0));
        // Held-out half-step error is finite and within half a point of the
        // continuous error (the rounding step per side is at most 0.25).
        let validation_mae = report.validation_mae.unwrap();
        let half_mae = report.validation_half_step_mae.unwrap();
        assert!((half_mae - validation_mae).abs() <= 0.5);
    }

    #[test]
    fn top_positive_sign_filter_keeps_feature_known_coverage() {
        let cfg = AffinityConfig {
            shrinkage: 1.0,
            ridge: 1.0,
            ..AffinityConfig::default()
        };
        // Train mean is 3.25. The low-rated writer has a negative effect, so
        // TopPositive filters it out of the pooled map even though its feature
        // was known during training; an unseen creator is genuinely unknown.
        let train = [
            row("t1", 4.0, 1, vec![feat("creator:writer", "positive")]),
            row("t2", 2.5, 2, vec![feat("creator:writer", "negative")]),
        ];
        let (train_rows, _) = prepare(&train, None, &cfg);
        let mut fit_state = fit(&train_rows, &cfg);
        fit_state.pooling = Pooling::TopPositive;
        let held_out = [
            row("h1", 3.5, 3, vec![feat("creator:writer", "negative")]),
            row("h2", 3.5, 4, vec![feat("creator:unseen", "other")]),
        ];
        let (held_out_rows, _) = prepare(&held_out, None, &cfg);
        let folds = pool_fold(&held_out_rows, &fit_state);
        assert!(folds.iter().all(|(_, pooled, _)| pooled.is_empty()));
        let metrics = fold_metrics(
            &folds,
            fit_state.mean,
            &BTreeMap::<String, f64>::new(),
            &cfg,
        );
        assert_eq!(fit_state.mean, 3.25);
        assert_eq!(metrics.mae, 0.25);
        assert_eq!(round_half_step(3.25), 3.5);
        assert_eq!(metrics.half_step_mae, 0.0);
        assert_eq!(metrics.coverage, 0.5);
    }

    #[test]
    fn half_step_rounding_uses_deterministic_half_up_ties() {
        for (input, expected) in [
            (0.1, 0.5),
            (0.24, 0.5),
            (0.25, 0.5),
            (3.24, 3.0),
            (3.25, 3.5),
            (3.74, 3.5),
            (3.75, 4.0),
            (4.82, 5.0),
            (5.0, 5.0),
        ] {
            assert_eq!(round_half_step(input), expected, "input {input}");
        }
    }
}
