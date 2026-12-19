//! Frozen full-history fixture (#7174): post-canonicalization model input.
//!
//! Loads `wolverine_65_full_affinity.json`, feeds the actual statistical
//! core, and pins the frozen oracle that the fixture itself declares:
//! 3,366 canonical rated rows, mean, 18/18 known target features,
//! 1,349 matching historical issues and the 2,173/520/673
//! chronological split. The target-prediction test also pins the
//! estimate the predictor *returns* (and its half-step display), not
//! only the oracle's declared raw score.

use comicpile_roll_service::affinity::{
    affinity_backtest, predict_affinity, round_half_step, AffinityConfig, AffinityFeature,
    AffinityStatus, BacktestStatus, IssueReadStatus, Pooling, RatedIssue, SelectedModel,
    DEFAULT_ESTIMATE,
};
use serde::Deserialize;
use serde_json::Value;

const FIXTURE: &str = include_str!("wolverine_65_full_affinity.json");

/// Frozen reference values declared by the #7185 fixture README and
/// oracle. These are the pinned regression bounds (#7174), not values
/// re-read from the model under test.
const PINNED_SELECTED: f64 = 2.980_164_798_304_94;
const PINNED_COMBINED_MEAN: f64 = 3.076991949381549;
const PINNED_COMBINED_EXTREMA: f64 = 3.027448221871172;
const PINNED_CREATOR_MEAN: f64 = 3.0751290434075753;
const PINNED_MEAN: f64 = 3.4107248960190137;

fn field<'a>(root: &'a Value, key: &str) -> &'a Value {
    root.get(key)
        .unwrap_or_else(|| panic!("fixture missing {key}"))
}

// A malformed frozen fixture must fail loudly with what was expected,
// never silently default: these helpers are the expect-with-message
// pattern for fixture parsing, in place of `unwrap`/`expect`.
fn required<T>(value: Option<T>, what: &str) -> T {
    match value {
        Some(value) => value,
        None => panic!("fixture missing {what}"),
    }
}

fn parsed<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("fixture {what}: {error}"),
    }
}

fn string_list(root: &Value, key: &str) -> Vec<String> {
    required(field(root, key).as_array(), &format!("{key} array"))
        .iter()
        .map(|v| required(v.as_str(), "string entry").to_string())
        .collect()
}

fn usize_list(root: &Value, key: &str) -> Vec<usize> {
    required(field(root, key).as_array(), &format!("{key} array"))
        .iter()
        .map(|v| required(v.as_u64(), "number entry") as usize)
        .collect()
}

#[derive(Deserialize)]
struct OracleMetrics {
    mae: f64,
}

#[derive(Deserialize)]
struct Oracle {
    history: usize,
    raw_rows: usize,
    invalid_ratings: Vec<i64>,
    target_count: usize,
    known: usize,
    matching: usize,
    mean: f64,
    split: Vec<usize>,
    winner: String,
    validation: OracleMetrics,
    test: OracleMetrics,
    score: f64,
    display: i64,
    comparison: Vec<OracleComparison>,
}

#[derive(Deserialize)]
struct OracleComparison {
    name: String,
    val: OracleMetrics,
    test: OracleMetrics,
    raw: f64,
}

#[derive(Deserialize)]
struct TargetLabel {
    index: usize,
    feature: String,
    label: String,
}

struct Loaded {
    history: Vec<RatedIssue>,
    target_id: String,
    target_features: Vec<AffinityFeature>,
}

fn load() -> (Loaded, Oracle) {
    let root: Value = parsed(serde_json::from_str(FIXTURE), "fixture JSON");
    assert_eq!(
        required(field(&root, "format").as_str(), "format string"),
        "comicpile_affinity_frozen_v1"
    );
    let oracle: Oracle = parsed(
        serde_json::from_value(field(&root, "oracle").clone()),
        "oracle schema",
    );
    let namespaces = string_list(&root, "feature_namespaces");
    let target_indices = usize_list(&root, "target_feature_indices");
    let target_labels: Vec<TargetLabel> =
        required(field(&root, "target_feature_labels").as_array(), "array")
            .iter()
            .map(|v| parsed(serde_json::from_value(v.clone()), "target label"))
            .collect();
    let label_by_index: std::collections::BTreeMap<usize, TargetLabel> = target_labels
        .into_iter()
        .map(|entry| (entry.index, entry))
        .collect();

    // Identity per feature index: the frozen target labels carry the real
    // stable ids; other indices are distinct synthetic identities.
    let mut identity: Vec<(String, String)> = Vec::with_capacity(namespaces.len());
    let mut display: Vec<String> = Vec::with_capacity(namespaces.len());
    for (index, namespace) in namespaces.iter().enumerate() {
        let (stable_id, label) = match label_by_index.get(&index) {
            Some(entry) => (
                required(
                    entry.feature.split('|').nth(1),
                    "stable id segment in target feature label",
                )
                .to_string(),
                entry.label.clone(),
            ),
            None => (format!("f{index}"), format!("f{index}")),
        };
        identity.push((namespace.clone(), stable_id));
        display.push(label);
    }
    let features_of_index: Vec<AffinityFeature> = identity
        .iter()
        .enumerate()
        .map(|(index, (namespace, stable_id))| {
            AffinityFeature::new(
                namespace.clone(),
                stable_id.clone(),
                display[index].clone(),
                "full_affinity_fixture",
            )
        })
        .collect();

    let rows = required(field(&root, "rows").as_array(), "rows array");
    let mut history = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let rated_at = required(row[0].as_i64(), "timestamp");
        let series = required(row[1].as_i64(), "series index");
        let rating = required(row[2].as_f64(), "rating");
        let feature_indices: Vec<usize> = required(row[3].as_array(), "feature index array")
            .iter()
            .map(|v| required(v.as_u64(), "index") as usize)
            .collect();
        let features = feature_indices
            .iter()
            .map(|&feature| features_of_index[feature].clone())
            .collect();
        history.push(RatedIssue {
            issue_id: format!("issue-{index}"),
            rating,
            rated_at,
            batch_id: None,
            series_id: Some(format!("series-{series}")),
            read_status: IssueReadStatus::Unknown,
            features,
        });
    }

    let target_features = target_indices
        .iter()
        .map(|&index| features_of_index[index].clone())
        .collect();
    (
        Loaded {
            history,
            target_id: "target".to_string(),
            target_features,
        },
        oracle,
    )
}

fn assert_oracle_invariants(oracle: &Oracle, loaded: &Loaded) {
    assert_eq!(oracle.history, 3366, "frozen history row count");
    assert_eq!(oracle.raw_rows, 3372, "raw projection row count");
    assert_eq!(oracle.invalid_ratings, vec![0], "invalid ratings");
    assert_eq!(oracle.target_count, 18, "target feature count");
    assert_eq!(oracle.known, 18, "known target features");
    assert_eq!(oracle.matching, 1349, "matching historical issues");
    assert_eq!(oracle.split, vec![2173, 520, 673], "chronological split");
    assert_eq!(loaded.history.len(), oracle.history, "loaded history rows");
    assert_eq!(loaded.target_features.len(), oracle.target_count);
    assert_eq!(
        loaded
            .target_features
            .iter()
            .filter(|feature| feature.namespace.starts_with("creator:"))
            .count(),
        6,
        "target creator-role features"
    );
    assert_eq!(
        loaded
            .target_features
            .iter()
            .filter(|feature| feature.namespace == "character")
            .count(),
        9,
        "target character features"
    );
    assert_eq!(
        loaded
            .target_features
            .iter()
            .filter(|feature| feature.namespace == "team")
            .count(),
        2,
        "target team features"
    );
    let custom: Vec<_> = loaded
        .target_features
        .iter()
        .filter(|feature| feature.namespace == "custom")
        .collect();
    assert_eq!(custom.len(), 1, "target custom tag features");
    assert_eq!(custom[0].display_label, "x-men");
    let mean: f64 =
        loaded.history.iter().map(|row| row.rating).sum::<f64>() / loaded.history.len() as f64;
    assert!(
        (mean - oracle.mean).abs() < 1e-9,
        "mean {mean} vs {}",
        oracle.mean
    );
    for feature in &loaded.target_features {
        assert!(
            loaded.history.iter().any(|row| row
                .features
                .iter()
                .any(|f| f.namespace == feature.namespace && f.stable_id == feature.stable_id)),
            "target feature {} missing from history",
            feature.stable_id
        );
    }
    // The frozen comparison table is part of the oracle.
    assert_eq!(
        oracle
            .comparison
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "semantic_mean_equal",
            "combined_mean_ridge",
            "combined_extrema_ridge",
            "creator_mean_ridge",
            "personal_mean"
        ]
    );
    // The winner's raw is the frozen score, and every raw is a legal
    // rating (0.5-5.0).
    for entry in &oracle.comparison {
        assert!(
            entry.raw >= 0.5 && entry.raw <= 5.0,
            "{} outside range",
            entry.raw
        );
    }
    let winner = required(
        oracle
            .comparison
            .iter()
            .find(|entry| entry.name == oracle.winner),
        "winner in comparison",
    );
    assert!(
        (winner.raw - oracle.score).abs() < 1e-8,
        "winner raw vs score"
    );
    assert_eq!(oracle.display, 3, "display half step");

    // Pin every frozen candidate prediction and the fixture mean to the
    // independent reference values (#7174). Reading them only from the
    // fixture could let an edited oracle pass silently.
    for (name, expected) in [
        ("semantic_mean_equal", PINNED_SELECTED),
        ("combined_mean_ridge", PINNED_COMBINED_MEAN),
        ("combined_extrema_ridge", PINNED_COMBINED_EXTREMA),
        ("creator_mean_ridge", PINNED_CREATOR_MEAN),
        ("personal_mean", PINNED_MEAN),
    ] {
        let entry = required(
            oracle.comparison.iter().find(|entry| entry.name == name),
            &format!("{name} comparison"),
        );
        assert!(
            (entry.raw - expected).abs() < 1e-8,
            "{name} raw {} vs pinned {expected}",
            entry.raw
        );
    }
    assert!(
        (oracle.mean - PINNED_MEAN).abs() < 1e-8,
        "mean {} vs pinned {PINNED_MEAN}",
        oracle.mean
    );
    // Selection used validation only: the winner has the lowest
    // validation MAE, while another candidate has a lower test MAE.
    // A test-fold picker would have chosen differently.
    let combined = required(
        oracle
            .comparison
            .iter()
            .find(|entry| entry.name == "combined_mean_ridge"),
        "combined mean comparison",
    );
    let extrema = required(
        oracle
            .comparison
            .iter()
            .find(|entry| entry.name == "combined_extrema_ridge"),
        "combined extrema comparison",
    );
    assert!(
        winner.val.mae < combined.val.mae && winner.val.mae < extrema.val.mae,
        "winner validation MAE {} must beat combined candidates",
        winner.val.mae
    );
    assert!(
        extrema.test.mae < winner.test.mae,
        "frozen fixture must have a better test MAE on a non-winner to prove validation-only selection"
    );
    assert!(
        (oracle.validation.mae - winner.val.mae).abs() < 1e-12,
        "oracle validation MAE must equal the winner validation MAE"
    );
    assert!(
        (oracle.test.mae - winner.test.mae).abs() < 1e-12,
        "oracle test MAE must equal the winner test MAE"
    );
}

#[test]
fn full_history_fixture_pins_oracle() {
    let (loaded, oracle) = load();
    assert_oracle_invariants(&oracle, &loaded);
}

#[test]
fn full_history_backtest_keeps_frozen_split() {
    let (loaded, oracle) = load();
    assert_oracle_invariants(&oracle, &loaded);
    let report = affinity_backtest(&loaded.history, AffinityConfig::default());
    assert_eq!(report.status, BacktestStatus::Completed, "{report:?}");
    assert_eq!(report.selected_model, SelectedModel::SemanticMeanEqual);
    assert_eq!(report.pooling, Pooling::Mean);
    assert!(
        (required(report.validation_mae, "validation MAE") - oracle.validation.mae).abs() < 1e-8
    );
    assert!((required(report.test_mae, "test MAE") - oracle.test.mae).abs() < 1e-8);
    assert_eq!(report.usable_rows, oracle.history);
    assert_eq!(report.train_rows, oracle.split[0]);
    assert_eq!(report.validation_rows, oracle.split[1]);
    assert_eq!(report.test_rows, oracle.split[2]);
}

#[test]
fn full_history_target_prediction_reports_frozen_evidence() {
    let (loaded, oracle) = load();
    assert_oracle_invariants(&oracle, &loaded);
    // Same production entry the handler reaches via
    // `CreatorAffinityInput::predict`.
    let pred = predict_affinity(
        &loaded.history,
        &loaded.target_id,
        &loaded.target_features,
        AffinityConfig::default(),
    );
    assert_eq!(pred.status, AffinityStatus::Ready, "{pred:?}");
    assert_eq!(pred.selected_model, SelectedModel::SemanticMeanEqual);
    assert_eq!(
        pred.coefficients
            .iter()
            .map(|c| (c.namespace.as_str(), c.coefficient))
            .collect::<Vec<_>>(),
        vec![
            ("character", 1.0),
            ("custom", 1.0),
            ("story_arc", 1.0),
            ("team", 1.0)
        ]
    );
    assert_eq!(pred.target_feature_count, oracle.target_count);
    assert_eq!(pred.known_feature_count, oracle.known);
    assert_eq!(pred.matching_evidence_issues, oracle.matching);
    // The predictor's returned estimate itself must equal the frozen
    // oracle score. Comparing only the oracle's declared winner raw
    // (above) cannot catch an unwired estimate (`None` or the default).
    let estimate = match pred.estimate {
        Some(estimate) => estimate,
        None => panic!("predictor returned no estimate: {pred:?}"),
    };
    assert!(
        (estimate - oracle.score).abs() < 1e-8,
        "predictor estimate {estimate} vs oracle score {}",
        oracle.score
    );
    assert!(
        (estimate - PINNED_SELECTED).abs() < 1e-8,
        "predictor estimate {estimate} vs pinned {PINNED_SELECTED}"
    );
    assert!(
        (estimate - DEFAULT_ESTIMATE).abs() > 0.1,
        "frozen oracle must not be the default fallback: {estimate}"
    );
    // Its displayed half-step value, via the production rounding helper
    // (no duplicated rounding logic here): oracle display 3 is 3.0/5.
    assert_eq!(
        round_half_step(estimate),
        oracle.display as f64,
        "half-step display for estimate {estimate}"
    );
    assert_eq!(round_half_step(estimate), 3.0);
}

#[test]
fn insufficient_history_prediction_returns_default_estimate() {
    let pred = predict_affinity(&[], "target", &[], AffinityConfig::default());
    assert_eq!(pred.status, AffinityStatus::InsufficientHistory, "{pred:?}");
    assert_eq!(pred.estimate, Some(DEFAULT_ESTIMATE));
}
