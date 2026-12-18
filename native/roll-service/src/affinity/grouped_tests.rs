//! Series-grouped sensitivity tests (#7023 slice 4): whole series never
//! straddle folds, splits are deterministic, and the grouped report
//! exposes the inflation a straddling series creates chronologically.

use std::collections::BTreeSet;

use super::engine::prepare;
use super::selection::series_grouped_split;
use super::*;

fn feat(namespace: &str, stable_id: &str) -> AffinityFeature {
    AffinityFeature::new(namespace, stable_id, stable_id, "test")
}

fn srow(
    issue: &str,
    rating: f64,
    t: i64,
    series: Option<&str>,
    features: Vec<AffinityFeature>,
) -> RatedIssue {
    RatedIssue {
        issue_id: issue.to_string(),
        rating,
        rated_at: t,
        batch_id: None,
        series_id: series.map(str::to_string),
        features,
    }
}

fn test_cfg() -> AffinityConfig {
    AffinityConfig {
        shrinkage: 2.0,
        ridge: 1.0,
        ..AffinityConfig::default()
    }
}

/// Three series interleaved round-robin in time: A and B always rated
/// 5.0 by creator 100, C always rated 1.0 by creator 200.
fn straddle_history() -> Vec<RatedIssue> {
    let mut history = Vec::new();
    for i in 0..30i64 {
        let (series, rating, creator) = match i % 3 {
            0 => ("A", 5.0, "100"),
            1 => ("B", 5.0, "100"),
            _ => ("C", 1.0, "200"),
        };
        history.push(srow(
            &format!("issue-{i}"),
            rating,
            i,
            Some(series),
            vec![feat("creator:writer", creator)],
        ));
    }
    history
}

fn fold_series(fold: &[super::engine::PreparedRow]) -> BTreeSet<String> {
    fold.iter()
        .filter_map(|row| row.series_id.clone())
        .collect()
}

#[test]
fn series_never_straddles_folds() {
    let (rows, _) = prepare(&straddle_history(), None, &test_cfg());
    let (train, validation, test) =
        series_grouped_split(&rows).expect("three series form grouped folds");
    let train_series = fold_series(&train);
    let validation_series = fold_series(&validation);
    let test_series = fold_series(&test);
    assert!(train_series.is_disjoint(&validation_series));
    assert!(train_series.is_disjoint(&test_series));
    assert!(validation_series.is_disjoint(&test_series));
    let union: BTreeSet<String> = train_series
        .into_iter()
        .chain(validation_series)
        .chain(test_series)
        .collect();
    assert_eq!(union, BTreeSet::from(["A".into(), "B".into(), "C".into()]));
    assert_eq!(train.len() + validation.len() + test.len(), rows.len());
}

#[test]
fn grouped_split_is_deterministic() {
    let (rows, _) = prepare(&straddle_history(), None, &test_cfg());
    let first = series_grouped_split(&rows).expect("grouped split");
    let second = series_grouped_split(&rows).expect("grouped split");
    let ids = |folds: &(
        Vec<super::engine::PreparedRow>,
        Vec<super::engine::PreparedRow>,
        Vec<super::engine::PreparedRow>,
    )| {
        folds
            .0
            .iter()
            .chain(&folds.1)
            .chain(&folds.2)
            .map(|r| r.issue_id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&first), ids(&second));
}

#[test]
fn grouped_sensitivity_exposes_chronological_inflation() {
    let history = straddle_history();
    let first = affinity_backtest(&history, test_cfg());
    let second = affinity_backtest(&history, test_cfg());
    assert_eq!(first, second);
    assert_eq!(first.status, BacktestStatus::Completed);
    assert_eq!(first.series_grouped_status, BacktestStatus::Completed);
    // Grouped: train is series A alone (all 5.0, effect 0), so series
    // C's 1.0 issues are predicted at the train mean 5.0 — honest
    // sensitivity error, far above the chronological test error where
    // every series straddles and both creators are already known.
    let grouped_mae = first.series_grouped_test_mae.unwrap();
    assert!(
        (grouped_mae - 4.0).abs() < 1e-9,
        "grouped MAE {grouped_mae}"
    );
    let chronological_mae = first.test_mae.unwrap();
    assert!(
        grouped_mae > chronological_mae,
        "grouped {grouped_mae} should exceed chronological {chronological_mae}"
    );
    assert_eq!(first.series_grouped_test_rows, 10);
    assert_eq!(first.series_grouped_train_rows, 10);
}

#[test]
fn single_series_history_reports_grouped_insufficient_only() {
    let mut history = Vec::new();
    for i in 0..20i64 {
        history.push(srow(
            &format!("issue-{i}"),
            if i % 2 == 0 { 5.0 } else { 1.0 },
            i,
            Some("only"),
            vec![feat("creator:writer", "100")],
        ));
    }
    let report = affinity_backtest(&history, AffinityConfig::default());
    // Chronological folds still work within the one series.
    assert_eq!(report.status, BacktestStatus::Completed);
    // But no series-grouped folds exist: typed insufficient sensitivity.
    assert_eq!(
        report.series_grouped_status,
        BacktestStatus::InsufficientHistory
    );
    assert_eq!(report.series_grouped_test_mae, None);
    assert_eq!(report.series_grouped_validation_mae, None);
    assert_eq!(report.series_grouped_train_rows, 0);
    assert_eq!(
        report.series_grouped_model,
        SelectedModel::FallbackEqualNamespaces
    );
}

#[test]
fn missing_series_forms_singleton_groups() {
    // No series provenance at all: each issue is its own group, so the
    // grouped split still completes (grouped order == chronological).
    let mut history = Vec::new();
    for i in 0..20i64 {
        history.push(srow(
            &format!("issue-{i}"),
            3.0 + (i % 3) as f64,
            i,
            None,
            vec![feat("creator:writer", &format!("{}", 100 + i % 4))],
        ));
    }
    let report = affinity_backtest(&history, AffinityConfig::default());
    assert_eq!(report.series_grouped_status, BacktestStatus::Completed);
    assert_eq!(
        report.series_grouped_train_rows
            + report.series_grouped_validation_rows
            + report.series_grouped_test_rows,
        20
    );
}

#[test]
fn validation_selects_signed_extrema_for_large_cast_without_test_leakage() {
    let cast: Vec<_> = (0..50).map(|i| feat("cast", &i.to_string())).collect();
    let with = |id| {
        let mut features = cast.clone();
        features.push(feat("cast", id));
        features
    };
    let mut history = Vec::new();
    for t in 0..20 {
        let (rating, features) = match t {
            0..=3 => (4.9, vec![feat("cast", "hero")]),
            4..=7 => (1., vec![feat("cast", "villain")]),
            8..=11 => (3., cast.clone()),
            _ if t % 2 == 0 => (5., with("hero")),
            _ => (1., with("villain")),
        };
        let r = srow(
            &t.to_string(),
            rating,
            t,
            Some(&format!("series-{t}")),
            features,
        );
        history.push(r);
    }
    let cfg = test_cfg();
    let report = affinity_backtest(&history, cfg.clone());
    assert_eq!(report.pooling, Pooling::SignedExtrema);
    assert_eq!(report.series_grouped_pooling, Pooling::SignedExtrema);
    let prediction = predict_affinity(&history, "target", &with("hero"), cfg.clone());
    assert!(prediction.estimate.unwrap() > 4.0);
    let mut mixed = with("hero");
    mixed.push(feat("cast", "villain"));
    let p = predict_affinity(&history, "target", &mixed, cfg.clone());
    assert!(p.contributions.iter().any(|x| x.contribution > 0.));
    assert!(p.contributions.iter().any(|x| x.contribution < 0.));
    let delta: f64 = p.contributions.iter().map(|x| x.contribution).sum();
    assert!(delta.abs() > 1e-4);
    assert!((p.estimate.unwrap() - p.personal_mean.unwrap() - delta).abs() < 1e-10);
    for r in &mut history[16..] {
        r.rating = 3.;
    }
    history.reverse();
    let changed = affinity_backtest(&history, cfg.clone());
    assert_eq!(changed.pooling, report.pooling);
    assert_eq!(changed.selected_model, report.selected_model);
    assert_eq!(changed.validation_mae, report.validation_mae);
    assert_ne!(changed.test_mae, report.test_mae);
    for r in &mut history {
        r.rating = 3.;
    }
    let tied = affinity_backtest(&history, cfg);
    assert_eq!(tied.pooling, Pooling::Mean);
    assert_eq!(tied.selected_model, SelectedModel::PersonalMean);
}

// ---------------------------------------------------------------------------
// #7171 family comparison: creator-only, tag-only, combined and
// personal-baseline families on identical chronological folds.

fn frow(issue: &str, rating: f64, t: i64, features: Vec<AffinityFeature>) -> RatedIssue {
    RatedIssue {
        issue_id: issue.to_string(),
        rating,
        rated_at: t,
        batch_id: None,
        series_id: None,
        features,
    }
}

fn tfeat(namespace: &str, stable_id: &str, assigned_at: Option<i64>) -> AffinityFeature {
    AffinityFeature::new_tag(namespace, stable_id, stable_id, "test", assigned_at)
}

/// Twenty rows: the first half likes `creator:writer`/`person:a`, the
/// second half dislikes it; a `character`/`char:x` tag rides along in
/// every row without any predictive pattern.
fn family_mixed_history() -> Vec<RatedIssue> {
    let mut history = Vec::new();
    for t in 0..20i64 {
        let (rating, features) = if t < 12 {
            (5.0, vec![feat("creator:writer", "person:a")])
        } else {
            (1.0, vec![feat("creator:writer", "person:a")])
        };
        let mut features = features;
        features.push(feat("character", "char:x"));
        history.push(frow(&format!("issue-{t}"), rating, t, features));
    }
    history
}

#[test]
fn family_backtest_compares_four_families_on_identical_folds() {
    let report = affinity_backtest(&family_mixed_history(), test_cfg());
    assert_eq!(report.status, BacktestStatus::Completed);
    assert_eq!(report.families.len(), 4);
    for (index, family) in report.families.iter().enumerate() {
        assert_eq!(family.family, AFFINITY_FAMILIES[index]);
        assert_eq!(family.train_rows, report.train_rows);
        assert_eq!(family.validation_rows, report.validation_rows);
        assert_eq!(family.test_rows, report.test_rows);
    }
    // The top-level report is the combined family: its test metrics are
    // the untouched test metrics of the combined selection.
    let combined = &report.families[2];
    assert_eq!(report.selected_model, combined.model);
    assert_eq!(report.validation_mae, combined.validation_mae);
    assert_eq!(report.validation_rmse, combined.validation_rmse);
    assert_eq!(report.test_mae, combined.test_mae);
    assert_eq!(report.test_rmse, combined.test_rmse);
    assert_eq!(report.validation_coverage, combined.validation_coverage);
    assert_eq!(report.test_coverage, combined.test_coverage);
    // Every family's test metrics come from its own validation-selected
    // model; all four families share the same fold partition.
    for family in &report.families {
        assert!(family.validation_mae.is_some());
        assert!(family.test_mae.is_some());
        assert!(family.validation_coverage.is_some());
        assert!(family.test_coverage.is_some());
    }
}

#[test]
fn tag_only_family_can_be_selected_when_creator_evidence_is_absent() {
    // Twenty rows; only tag evidence exists: one tag in every row and
    // a rating break after row 14. The tag-only family may select a
    // tag model while the creator-only family has no creator
    // evidence at all and degenerates to the personal baseline.
    let mut history = Vec::new();
    for t in 0..20i64 {
        let (rating, tag) = match t {
            0..=4 => (5.0, "char:x"),
            _ if t < 10 => (1.0, "char:x"),
            _ if t < 15 => (5.0, "char:y"),
            _ => (1.0, "char:y"),
        };
        history.push(frow(
            &format!("issue-{t}"),
            rating,
            t,
            vec![feat("character", tag)],
        ));
    }
    let report = affinity_backtest(&history, test_cfg());
    let creator_only = &report.families[0];
    let tag_only = &report.families[1];
    // No creator evidence: the creator-only family degenerates to the
    // personal baseline, so tag-only is the only family that can win.
    assert_eq!(creator_only.model, SelectedModel::PersonalMean);
    assert_ne!(tag_only.model, SelectedModel::PersonalMean);
    assert!(matches!(
        tag_only.model,
        SelectedModel::SemanticMeanEqual
            | SelectedModel::CombinedMeanRidge
            | SelectedModel::LearnedNamespaces
            | SelectedModel::SingleNamespace(_)
    ));
}

#[test]
fn fixture_where_tags_lose_keeps_the_creator_model() {
    // Creator signal only; a constant, non-predictive tag rides along
    // in every row. The combined family must not be pushed to a tag
    // model by that noise.
    let report = affinity_backtest(&family_mixed_history(), test_cfg());
    let creator_only = &report.families[0];
    let combined = &report.families[2];
    assert_eq!(combined.model, creator_only.model);
}

#[test]
fn as_of_run_excludes_later_tag_assignments() {
    // The `character`/`char:x` tag is assigned at t=14, after the
    // ratings of rows 0..=13. The as-of run must hide it there; the
    // retrospective run must keep it and label itself retrospective.
    let mut history = Vec::new();
    for t in 0..20i64 {
        let rating = if t < 15 { 5.0 } else { 1.0 };
        let feature = tfeat("character", "char:x", Some(14));
        history.push(frow(&format!("issue-{t}"), rating, t, vec![feature]));
    }
    let as_of = affinity_backtest(&history, test_cfg());
    assert!(!as_of.retrospective);
    // The as-of run equals the same history with the later tag
    // assignments removed from the earlier rows.
    let mut trimmed = history.clone();
    for row in trimmed.iter_mut() {
        if row.rated_at < 14 {
            row.features.retain(|feature| feature.assigned_at.is_none());
        }
    }
    let trimmed_report = affinity_backtest(&trimmed, test_cfg());
    assert_eq!(as_of, trimmed_report);
    // The retrospective run keeps the tag for every row and is
    // separately labelled.
    let retrospective = affinity_backtest_retrospective(&history, test_cfg());
    assert!(retrospective.retrospective);
    assert_ne!(retrospective, as_of);
    // Every row keeps the tag in the retrospective run, so the
    // tag-only family reports tag evidence in all folds.
    let tag_only = &retrospective.families[1];
    assert_eq!(tag_only.validation_coverage.unwrap(), 1.0);
    assert_eq!(tag_only.test_coverage.unwrap(), 1.0);
    // In the as-of run rows 0..=13 carry no tag, so the tag-only
    // family's coverage is below full in the validation fold.
    let as_of_tag_only = &as_of.families[1];
    assert!(as_of_tag_only.validation_coverage.unwrap() < 1.0);
}

#[test]
fn family_reports_keep_the_chronological_folds_under_series_dominance() {
    // One series dominates the fold structure (see
    // `straddle_history`): the family comparison must still use the
    // identical chronological folds, while the series-grouped
    // sensitivity check reports the confounding.
    let report = affinity_backtest(&straddle_history(), test_cfg());
    assert_eq!(report.status, BacktestStatus::Completed);
    assert_eq!(report.series_grouped_status, BacktestStatus::Completed);
    for family in &report.families {
        assert_eq!(family.train_rows, report.train_rows);
        assert_eq!(family.validation_rows, report.validation_rows);
        assert_eq!(family.test_rows, report.test_rows);
    }
}
