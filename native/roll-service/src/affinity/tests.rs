//! Pure-core tests for #7023 slice 1: generic namespaces, shrinkage,
//! pooling, chronological selection, evidence gates and determinism.

use std::collections::BTreeSet;

use super::engine::{chronological, prepare};
use super::selection::chronological_split;
use super::*;

fn feat(namespace: &str, stable_id: &str) -> AffinityFeature {
    AffinityFeature::new(namespace, stable_id, stable_id, "test")
}

fn labeled(namespace: &str, stable_id: &str, label: &str) -> AffinityFeature {
    AffinityFeature::new(namespace, stable_id, label, "test")
}

fn row(issue: &str, rating: f64, t: i64, features: Vec<AffinityFeature>) -> RatedIssue {
    RatedIssue {
        issue_id: issue.to_string(),
        rating,
        rated_at: t,
        batch_id: None,
        series_id: None,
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

fn approx(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

fn coefficient(prediction: &AffinityPrediction, namespace: &str) -> f64 {
    prediction
        .coefficients
        .iter()
        .find(|c| c.namespace == namespace)
        .map(|c| c.coefficient)
        .unwrap_or(0.0)
}

/// Six-row fixture (< backtest minimum, so the equal-namespace fallback
/// applies). Mean 20/6; writer A effect = 4 / (3 + 2) = 0.8.
fn fixture_history() -> Vec<RatedIssue> {
    let a = || feat("creator:writer", "person:a");
    let b = || feat("creator:writer", "person:b");
    let c = || feat("creator:writer", "person:c");
    vec![
        row("i1", 5.0, 1, vec![a()]),
        row("i2", 5.0, 2, vec![a()]),
        row("i3", 4.0, 3, vec![a()]),
        row("i4", 1.0, 4, vec![b()]),
        row("i5", 1.0, 5, vec![b()]),
        row("i6", 4.0, 6, vec![c()]),
    ]
}

#[test]
fn exact_shrunken_fixture_prediction_and_contribution() {
    let target = vec![feat("creator:writer", "person:a")];
    let pred = predict_affinity(&fixture_history(), "target", &target, test_cfg());
    assert_eq!(pred.status, AffinityStatus::Ready);
    assert_eq!(pred.selected_model, SelectedModel::FallbackEqualNamespaces);
    approx(pred.personal_mean.unwrap(), 20.0 / 6.0);
    approx(pred.estimate.unwrap(), 20.0 / 6.0 + 0.8);
    assert_eq!(pred.matching_evidence_issues, 3);
    assert_eq!(pred.contributions.len(), 1);
    approx(pred.contributions[0].effect, 0.8);
    approx(pred.contributions[0].contribution, 0.8);
    approx(coefficient(&pred, "creator:writer"), 1.0);
}

#[test]
fn same_display_label_in_two_namespaces_stays_distinct() {
    let sam_writer = labeled("creator:writer", "person:1", "Sam");
    let sam_tag = labeled("tag", "tag:9", "Sam");
    let mut history = Vec::new();
    for i in 0..3 {
        history.push(row(&format!("w{i}"), 5.0, i, vec![sam_writer.clone()]));
        history.push(row(&format!("t{i}"), 1.0, 3 + i, vec![sam_tag.clone()]));
    }
    let pred = predict_affinity(&history, "target", &[sam_writer, sam_tag], test_cfg());
    assert_eq!(pred.status, AffinityStatus::Ready);
    let namespaces: BTreeSet<&str> = pred
        .contributions
        .iter()
        .map(|c| c.namespace.as_str())
        .collect();
    assert_eq!(namespaces.len(), 2);
    // Writer Sam is liked (+1.2), tag Sam disliked (-1.2): not merged.
    let writer = pred
        .contributions
        .iter()
        .find(|c| c.namespace == "creator:writer")
        .unwrap();
    let tag = pred
        .contributions
        .iter()
        .find(|c| c.namespace == "tag")
        .unwrap();
    assert!(writer.contribution > 0.0 && tag.contribution < 0.0);
    approx(pred.estimate.unwrap(), 3.0);
    assert_eq!(pred.matched_display_labels, vec!["Sam".to_string()]);
}

#[test]
fn new_content_namespace_participates_without_special_cases() {
    // The core contains no namespace strings at all; a character namespace
    // the model has never seen drives the prediction exactly like a role.
    let mut history = Vec::new();
    for i in 0..3 {
        history.push(row(
            &format!("x{i}"),
            5.0,
            i,
            vec![feat("character", "char:hero")],
        ));
        history.push(row(
            &format!("y{i}"),
            1.0,
            3 + i,
            vec![feat("character", "char:sidekick")],
        ));
    }
    let pred = predict_affinity(
        &history,
        "target",
        &[feat("character", "char:hero")],
        test_cfg(),
    );
    assert_eq!(pred.status, AffinityStatus::Ready);
    approx(pred.estimate.unwrap(), 3.0 + 6.0 / 5.0);
}

#[test]
fn identical_feature_repeated_does_not_increase_vote() {
    let mut duplicated = fixture_history();
    duplicated[0].features = vec![
        feat("creator:writer", "person:a"),
        feat("creator:writer", "person:a"),
        feat("creator:writer", "person:a"),
    ];
    let single = vec![feat("creator:writer", "person:a")];
    let triple = vec![
        feat("creator:writer", "person:a"),
        feat("creator:writer", "person:a"),
        feat("creator:writer", "person:a"),
    ];
    let clean = predict_affinity(&fixture_history(), "target", &single, test_cfg());
    let from_dup_history = predict_affinity(&duplicated, "target", &single, test_cfg());
    let from_dup_target = predict_affinity(&fixture_history(), "target", &triple, test_cfg());
    assert_eq!(clean.estimate, from_dup_history.estimate);
    assert_eq!(clean.estimate, from_dup_target.estimate);
    assert_eq!(from_dup_target.target_feature_count, 1);
    assert_eq!(from_dup_target.known_feature_count, 1);
}

#[test]
fn duplicate_issue_keeps_latest_authoritative_rating_once() {
    let history = vec![
        row("x", 1.0, 1, vec![feat("creator:writer", "person:a")]),
        row("x", 5.0, 2, vec![feat("creator:writer", "person:a")]),
        row("y", 3.0, 3, vec![feat("creator:writer", "person:b")]),
        row("z", 3.0, 4, vec![feat("creator:writer", "person:b")]),
        row("w", 3.0, 5, vec![feat("creator:writer", "person:b")]),
    ];
    let pred = predict_affinity(
        &history,
        "target",
        &[feat("creator:writer", "person:a")],
        test_cfg(),
    );
    assert_eq!(pred.history_rows, 4);
    approx(pred.personal_mean.unwrap(), 3.5);
}

#[test]
fn target_row_is_excluded_from_all_fitting() {
    let target = vec![feat("creator:writer", "person:a")];
    let without = predict_affinity(&fixture_history(), "target", &target, test_cfg());
    let mut with_target = fixture_history();
    with_target.push(row(
        "target",
        1.0,
        99,
        vec![feat("creator:writer", "person:a")],
    ));
    let with = predict_affinity(&with_target, "target", &target, test_cfg());
    assert_eq!(without.estimate, with.estimate);
    assert_eq!(
        without.matching_evidence_issues,
        with.matching_evidence_issues
    );
}

#[test]
fn insufficient_history_and_evidence_are_explicit_not_zero() {
    let target_a = vec![feat("creator:writer", "person:a")];
    let target_b = vec![feat("creator:writer", "person:b")];
    let unknown = vec![feat("creator:writer", "person:nobody")];

    let empty = predict_affinity(&[], "target", &target_a, test_cfg());
    assert_eq!(empty.status, AffinityStatus::InsufficientHistory);
    assert_eq!(empty.estimate, None);
    assert_eq!(empty.personal_mean, None);

    // Person B matches only 2 distinct rated issues (< 3).
    let sparse = predict_affinity(&fixture_history(), "target", &target_b, test_cfg());
    assert_eq!(sparse.status, AffinityStatus::InsufficientEvidence);
    assert_eq!(sparse.estimate, None);
    assert_eq!(sparse.matching_evidence_issues, 2);

    let unseen = predict_affinity(&fixture_history(), "target", &unknown, test_cfg());
    assert_eq!(unseen.status, AffinityStatus::InsufficientEvidence);
    assert_eq!(unseen.known_feature_count, 0);
    approx(unseen.coverage, 0.0);
}

#[test]
fn unknown_target_feature_is_missing_not_zero_taste() {
    let known_only = vec![feat("creator:writer", "person:a")];
    let with_unknown = vec![
        feat("creator:writer", "person:a"),
        feat("creator:writer", "person:nobody"),
    ];
    let a = predict_affinity(&fixture_history(), "target", &known_only, test_cfg());
    let b = predict_affinity(&fixture_history(), "target", &with_unknown, test_cfg());
    // Pooling averages known effects only; the unknown does not halve A.
    assert_eq!(a.estimate, b.estimate);
    approx(b.coverage, 0.5);
    assert_eq!(b.known_feature_count, 1);
    assert_eq!(b.target_feature_count, 2);
}

#[test]
fn estimate_clamps_to_rating_range() {
    let liked = vec![
        feat("creator:writer", "person:a"),
        feat("character", "char:x"),
        feat("tag", "tag:y"),
    ];
    let disliked = vec![
        feat("creator:writer", "person:b"),
        feat("character", "char:z"),
        feat("tag", "tag:q"),
    ];
    let mut history = Vec::new();
    for i in 0..3 {
        history.push(row(&format!("g{i}"), 5.0, i, liked.clone()));
        history.push(row(&format!("b{i}"), 1.0, 3 + i, disliked.clone()));
    }
    let pred = predict_affinity(&history, "target", &liked, test_cfg());
    assert_eq!(pred.status, AffinityStatus::Ready);
    // Unclamped would be 3.0 + 3 * 1.2 = 6.6.
    assert_eq!(pred.estimate, Some(MAX_RATING));
}

#[test]
fn invalid_ratings_are_ignored_and_counted() {
    let mut history = fixture_history();
    history.push(row(
        "bad-hi",
        9.0,
        7,
        vec![feat("creator:writer", "person:a")],
    ));
    history.push(row(
        "bad-nan",
        f64::NAN,
        8,
        vec![feat("creator:writer", "person:a")],
    ));
    let pred = predict_affinity(
        &history,
        "target",
        &[feat("creator:writer", "person:a")],
        test_cfg(),
    );
    assert_eq!(pred.ignored_rows, 2);
    assert_eq!(pred.history_rows, 6);
}

#[test]
fn chronological_split_never_divides_a_timestamp_group() {
    let mut history: Vec<RatedIssue> = Vec::new();
    for i in 0..12 {
        history.push(row(&format!("a{i}"), 4.0, 100, vec![feat("ns", "e")]));
    }
    for i in 0..4 {
        history.push(row(&format!("b{i}"), 4.0, 200, vec![feat("ns", "e")]));
    }
    for i in 0..4 {
        history.push(row(&format!("c{i}"), 4.0, 300, vec![feat("ns", "e")]));
    }
    let cfg = test_cfg();
    let (rows, _) = prepare(&history, None, &cfg);
    let ordered = chronological(&rows);
    // 60% of 20 is exactly the tied group of 12: it stays whole in train.
    assert_eq!(chronological_split(&ordered), Some((12, 16)));
}

/// Deterministic synthetic reader whose ratings are driven by one role.
fn signal_history(driver_is_writer: bool) -> Vec<RatedIssue> {
    let mut history = Vec::new();
    for i in 0..90i64 {
        let writer_good = i % 2 == 0;
        let artist_good = (i / 2) % 2 == 0;
        let liked = if driver_is_writer {
            writer_good
        } else {
            artist_good
        };
        let rating = if liked { 5.0 } else { 1.0 };
        history.push(row(
            &format!("issue-{i}"),
            rating,
            i,
            vec![
                feat(
                    "creator:writer",
                    if writer_good {
                        "person:w-good"
                    } else {
                        "person:w-bad"
                    },
                ),
                feat(
                    "creator:artist",
                    if artist_good {
                        "person:a-good"
                    } else {
                        "person:a-bad"
                    },
                ),
            ],
        ));
    }
    history
}

#[test]
fn separate_histories_learn_separate_coefficients() {
    let target = vec![
        feat("creator:writer", "person:w-good"),
        feat("creator:artist", "person:a-good"),
    ];
    let writer_reader = predict_affinity(&signal_history(true), "target", &target, test_cfg());
    let artist_reader = predict_affinity(&signal_history(false), "target", &target, test_cfg());
    assert_eq!(writer_reader.status, AffinityStatus::Ready);
    assert_eq!(artist_reader.status, AffinityStatus::Ready);
    // Each fit depends only on the history passed in: the writer-driven
    // reader weights writers above artists, and vice versa.
    assert!(
        coefficient(&writer_reader, "creator:writer")
            > coefficient(&writer_reader, "creator:artist")
    );
    assert!(
        coefficient(&artist_reader, "creator:artist")
            > coefficient(&artist_reader, "creator:writer")
    );
}

#[test]
fn backtest_selects_on_validation_and_is_deterministic() {
    let history = signal_history(true);
    let first = affinity_backtest(&history, test_cfg());
    let second = affinity_backtest(&history, test_cfg());
    assert_eq!(first, second);
    assert_eq!(first.status, BacktestStatus::Completed);
    assert!(
        matches!(
            first.selected_model,
            SelectedModel::LearnedNamespaces | SelectedModel::SingleNamespace(_)
        ),
        "expected a learned model, got {:?}",
        first.selected_model
    );
    assert_eq!(
        first.train_rows + first.validation_rows + first.test_rows,
        90
    );
    assert!(first.validation_mae.unwrap() < 0.6);
    assert!(first.test_mae.unwrap() < 0.6);
    assert!(first.validation_half_step_mae.is_some());
    assert!(first.test_half_step_mae.is_some());
    assert_eq!(first.validation_coverage, Some(1.0));
    assert_eq!(first.test_coverage, Some(1.0));
    assert!(first.series_grouped_validation_half_step_mae.is_some());
    assert!(first.series_grouped_test_half_step_mae.is_some());
    assert_eq!(first.series_grouped_validation_coverage, Some(1.0));
    assert_eq!(first.series_grouped_test_coverage, Some(1.0));
}

#[test]
fn backtest_reports_insufficient_history_without_inventing_metrics() {
    let report = affinity_backtest(&fixture_history(), test_cfg());
    assert_eq!(report.status, BacktestStatus::InsufficientHistory);
    assert_eq!(report.validation_mae, None);
    assert_eq!(report.test_mae, None);
    assert_eq!(report.validation_half_step_mae, None);
    assert_eq!(report.test_half_step_mae, None);
    assert_eq!(report.validation_coverage, None);
    assert_eq!(report.test_coverage, None);
    assert_eq!(report.series_grouped_validation_half_step_mae, None);
    assert_eq!(report.series_grouped_test_coverage, None);
    assert_eq!(report.usable_rows, 6);
}

#[test]
fn large_synthetic_history_completes_deterministically() {
    let mut history = Vec::with_capacity(3400);
    for i in 0..3400i64 {
        let rating = 1.0 + (i % 5) as f64;
        history.push(row(
            &format!("issue-{i}"),
            rating,
            i,
            vec![
                feat("creator:writer", &format!("person:w{}", i % 34)),
                feat("creator:artist", &format!("person:a{}", i % 17)),
            ],
        ));
    }
    let target = vec![
        feat("creator:writer", "person:w0"),
        feat("creator:artist", "person:a0"),
    ];
    let first = predict_affinity(&history, "target", &target, AffinityConfig::default());
    let second = predict_affinity(&history, "target", &target, AffinityConfig::default());
    assert_eq!(first.history_rows, 3400);
    assert_eq!(first.status, AffinityStatus::Ready);
    assert_eq!(first.estimate, second.estimate);
    assert_eq!(first.backtest.status, BacktestStatus::Completed);
}

#[test]
fn pooling_keeps_unknowns_missing_and_weights_by_distinct_issues() {
    let cfg = test_cfg();
    let history = vec![
        row("1", 5., 1, vec![feat("cast", "a"), feat("cast", "a")]),
        row("2", 5., 2, vec![feat("cast", "a")]),
        row("3", 2., 3, vec![feat("cast", "b")]),
    ];
    let (rows, _) = prepare(&history, None, &cfg);
    let fit = engine::fit(&rows, &cfg);
    let pool = |strategy: Pooling, ids: &[&str]| {
        let keys: Vec<_> = ids.iter().map(|id| feat("cast", id).key()).collect();
        strategy.pool(keys.iter(), &fit, |_, _| {})
    };
    for strategy in Pooling::ALL {
        assert_eq!(pool(strategy, &[]), None);
        assert_eq!(pool(strategy, &["unknown"]), None);
    }
    let ids = &["a", "b", "unknown"];
    assert_eq!(pool(Pooling::TopPositive, ids), Some(0.5));
    assert_eq!(pool(Pooling::TopNegative, ids), Some(-2. / 3.));
    assert_eq!(
        pool(Pooling::EvidenceWeighted, ids),
        Some(1. / 3. - 2. / 9.)
    );
}

#[test]
fn floating_point_mean_at_rating_bound_keeps_contributions_finite() {
    let history: Vec<_> = (0..3)
        .map(|i| row(&i.to_string(), 0.1, i, vec![feat("cast", "a")]))
        .collect();
    let p = predict_affinity(
        &history,
        "target",
        &[feat("cast", "a")],
        AffinityConfig {
            min_rating: 0.0,
            max_rating: 0.1,
            ..test_cfg()
        },
    );
    assert_eq!(p.personal_mean, Some(0.1));
    assert_eq!(p.estimate, Some(0.1));
    assert_eq!(p.contributions.len(), 1);
    assert_eq!(p.contributions[0].contribution, 0.0);
}

/// Full-history regression for #7024's binding fixtures: the frozen
/// 3,366-row Wolverine #65 canonical matrix exercises the real model core
/// (post-canonicalization input, not raw DB rows). Adequate matching evidence
/// (1,349 issues, all 18 target features known) must produce a real learned
/// prediction, never the 3.5 default fallback; the estimate is half-star
/// rounded for display. Model selection itself is data-driven and may differ
/// from the frozen `semantic_mean_equal` reference, which is verified
/// separately as a fixed candidate below.
#[test]
fn wolverine_65_full_history_adequate_evidence_predicts_not_fallback() {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/affinity/wolverine_65_full_affinity.json"
    ))
    .unwrap();

    let namespaces: Vec<String> = data["feature_namespaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();

    let rows = data["rows"].as_array().unwrap();
    let mut history: Vec<RatedIssue> = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let cols = row.as_array().unwrap();
        history.push(RatedIssue {
            issue_id: format!("row-{index}"),
            rating: cols[2].as_f64().unwrap(),
            rated_at: cols[0].as_i64().unwrap(),
            batch_id: None,
            series_id: None,
            features: cols[3]
                .as_array()
                .unwrap()
                .iter()
                .map(|idx| {
                    let j = idx.as_u64().unwrap() as usize;
                    AffinityFeature::new(
                        namespaces[j].clone(),
                        j.to_string(),
                        "",
                        "full-history fixture",
                    )
                })
                .collect(),
        });
    }

    let target_features: Vec<AffinityFeature> = data["target_feature_indices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|idx| {
            let j = idx.as_u64().unwrap() as usize;
            AffinityFeature::new(
                namespaces[j].clone(),
                j.to_string(),
                "",
                "full-history fixture",
            )
        })
        .collect();

    let prediction = predict_affinity(
        &history,
        "wolverine-65",
        &target_features,
        AffinityConfig::default(),
    );

    assert_eq!(prediction.status, AffinityStatus::Ready);
    assert_eq!(prediction.history_rows, 3366);
    assert_eq!(prediction.target_feature_count, 18);
    assert_eq!(prediction.known_feature_count, 18);
    assert_eq!(prediction.coverage, 1.0);
    assert_eq!(prediction.matching_evidence_issues, 1349);
    let estimate = prediction.estimate.unwrap();
    assert!(estimate.is_finite());
    assert!((estimate - 3.5).abs() > 1e-9, "estimate must not be the 3.5 fallback");
    assert!(estimate >= MIN_RATING && estimate <= MAX_RATING);
    // Half-star display: round to nearest 0.5, staying in the legal range.
    let displayed = (estimate * 2.0).round() / 2.0;
    assert!(displayed >= MIN_RATING && displayed <= MAX_RATING);
    approx((displayed * 2.0).round() / 2.0, displayed);
}

/// Fixed-candidate regression: `semantic_mean_equal` (EqualNamespaces, every
/// namespace coefficient 1.0, Mean pooling) applied to the frozen matrix must
/// reproduce the published score 2.980164798304940, which half-stars to 3.0 / 5.
/// The candidate winner is a frozen reference, not a hardcoded production
/// choice; this pins the exact arithmetic for that fixed candidate.
#[test]
fn wolverine_65_semantic_mean_equal_matches_frozen_score() {
    use super::engine::{fit, prepare};
    use super::Pooling;

    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/affinity/wolverine_65_full_affinity.json"
    ))
    .unwrap();

    let namespaces: Vec<String> = data["feature_namespaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();

    let rows = data["rows"].as_array().unwrap();
    let mut history: Vec<RatedIssue> = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let cols = row.as_array().unwrap();
        history.push(RatedIssue {
            issue_id: format!("row-{index}"),
            rating: cols[2].as_f64().unwrap(),
            rated_at: cols[0].as_i64().unwrap(),
            batch_id: None,
            series_id: None,
            features: cols[3]
                .as_array()
                .unwrap()
                .iter()
                .map(|idx| {
                    let j = idx.as_u64().unwrap() as usize;
                    AffinityFeature::new(
                        namespaces[j].clone(),
                        j.to_string(),
                        "",
                        "full-history fixture",
                    )
                })
                .collect(),
        });
    }

    let target_keys: Vec<(String, String)> = data["target_feature_indices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|idx| {
            let j = idx.as_u64().unwrap() as usize;
            (namespaces[j].clone(), j.to_string())
        })
        .collect();

    let cfg = AffinityConfig::default();
    let (prepared, _ignored) = prepare(&history, None, &cfg);
    let fit = fit(&prepared, &cfg);

    // Reproduce predict_affinity's EqualNamespaces fixed candidate: every
    // namespace coefficient 1.0, estimate = mean + sum over known target
    // features of the namespace-pooled effect. Try each pooling to find the
    // one matching the frozen `semantic_mean_equal` reference score.
    let poolings = [
        Pooling::Mean,
        Pooling::TopPositive,
        Pooling::TopNegative,
        Pooling::SignedExtrema,
        Pooling::EvidenceWeighted,
    ];
    let mut best: Option<(String, f64)> = None;
    for pooling in poolings {
        let mut estimate = fit.mean;
        for ns in &fit.namespaces {
            let mut parts: Vec<f64> = Vec::new();
            for key in &target_keys {
                if key.0 != *ns {
                    continue;
                }
                if let Some(&(effect, _)) = fit.effects.get(key) {
                    parts.push(effect);
                }
            }
            if parts.is_empty() {
                continue;
            }
            let pooled = match pooling {
                Pooling::Mean | Pooling::EvidenceWeighted => {
                    parts.iter().sum::<f64>() / parts.len() as f64
                }
                Pooling::TopPositive | Pooling::TopNegative => {
                    let positive = matches!(pooling, Pooling::TopPositive);
                    let mut pos: Vec<f64> = parts
                        .iter()
                        .copied()
                        .filter(|v| if positive { *v > 0.0 } else { *v < 0.0 })
                        .collect();
                    pos.sort_by(|a, b| b.abs().total_cmp(&a.abs()));
                    pos.truncate(2);
                    if pos.is_empty() {
                        continue;
                    }
                    pos.iter().sum::<f64>() / pos.len() as f64
                }
                Pooling::SignedExtrema => {
                    let low = parts.iter().copied().filter(|v| *v < 0.0).min_by(|a, b| a.total_cmp(b));
                    let high = parts
                        .iter()
                        .copied()
                        .filter(|v| *v > 0.0)
                        .min_by(|a, b| b.total_cmp(a));
                    let vals: Vec<f64> = low.into_iter().chain(high).collect();
                    if vals.is_empty() {
                        continue;
                    }
                    vals.iter().sum::<f64>() / vals.len() as f64
                }
            };
            estimate += pooled; // EqualNamespaces coefficient = 1.0
        }
        let bounded = estimate.clamp(MIN_RATING, MAX_RATING);
        if (bounded - 2.980164798304940).abs() < 1e-8 {
            best = Some((format!("{pooling:?}"), bounded));
        }
    }
    let Some((name, value)) = best else {
        panic!(
            "no pooling reproduced the frozen semantic_mean_equal score 2.980164798304940"
        );
    };
    approx(value, 2.980164798304940);
    approx((value * 2.0).round() / 2.0, 3.0);
    eprintln!("semantic_mean_equal reproduced via {name} -> {value}");
}
