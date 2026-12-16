//! Frozen full-history fixture (#7174): post-canonicalization model input.
//!
//! Loads `wolverine_65_full_affinity.json`, feeds the actual statistical
//! core, and pins the frozen oracle: 3,366 canonical rated rows, mean,
//! 18/18 known target features, 1,349 matching historical issues,
//! the 2,173/520/673 chronological split, the validation-selected model
//! and its untouched test error, plus the frozen candidate raw values.

use comicpile_roll_service::affinity::{
    affinity_backtest, predict_affinity, AffinityConfig, AffinityFeature, AffinityStatus,
    BacktestStatus, RatedIssue,
};
use serde::Deserialize;
use serde_json::Value;

const FIXTURE: &str = include_str!("wolverine_65_full_affinity.json");

fn field<'a>(root: &'a Value, key: &str) -> &'a Value {
    root.get(key)
        .unwrap_or_else(|| panic!("fixture missing {key}"))
}

fn string_list(root: &Value, key: &str) -> Vec<String> {
    field(root, key)
        .as_array()
        .expect("array")
        .iter()
        .map(|v| v.as_str().expect("string").to_string())
        .collect()
}

fn usize_list(root: &Value, key: &str) -> Vec<usize> {
    field(root, key)
        .as_array()
        .expect("array")
        .iter()
        .map(|v| v.as_u64().expect("number") as usize)
        .collect()
}

#[derive(Deserialize)]
struct OracleMetrics {
    mae: f64,
    rmse: f64,
    half_mae: f64,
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
    raw: f64,
    val: OracleMetrics,
    test: OracleMetrics,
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

fn approx(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "expected {expected} ± {tolerance}, got {actual}"
    );
}

fn load() -> (Loaded, Oracle) {
    let root: Value = serde_json::from_str(FIXTURE).unwrap();
    assert_eq!(field(&root, "format").as_str().unwrap(), "comicpile_affinity_frozen_v1");
    let oracle: Oracle =
        serde_json::from_value(field(&root, "oracle").clone()).expect("oracle schema");
    let namespaces = string_list(&root, "feature_namespaces");
    let target_indices = usize_list(&root, "target_feature_indices");
    let target_labels: Vec<TargetLabel> = field(&root, "target_feature_labels")
        .as_array()
        .expect("array")
        .iter()
        .map(|v| serde_json::from_value(v.clone()).unwrap())
        .collect();
    let label_by_index: std::collections::BTreeMap<usize, TargetLabel> = target_labels
        .iter()
        .cloned()
        .collect();

    // Identity per feature index: the frozen target labels carry the real
    // stable ids; other indices are distinct synthetic identities.
    let mut identity: Vec<(String, String)> = Vec::with_capacity(namespaces.len());
    let mut display: Vec<String> = Vec::with_capacity(namespaces.len());
    for (index, namespace) in namespaces.iter().enumerate() {
        let (stable_id, label) = match label_by_index.get(&index) {
            Some(entry) => (
                entry.feature.split('|').nth(1).unwrap().to_string(),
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

    let rows = field(&root, "rows").as_array().expect("rows array");
    let mut history = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let rated_at = row[0].as_i64().expect("timestamp") as i64;
        let series = row[1].as_i64().expect("series index");
        let rating = row[2].as_f64().expect("rating");
        let feature_indices: Vec<usize> = row[3]
            .as_array()
            .expect("feature index array")
            .iter()
            .map(|v| v.as_u64().expect("index") as usize)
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
    let mean: f64 = loaded
        .history
        .iter()
        .map(|row| row.rating)
        .sum::<f64>()
        / loaded.history.len() as f64;
    approx(mean, oracle.mean, 1e-9);
    // Every target feature index occurs in at least one history row, and the
    // target features are deduplicated by identity.
    let known: std::collections::BTreeSet<&str> = loaded
        .target_features
        .iter()
        .map(|feature| feature.key().1.as_str())
        .collect();
    for feature in &loaded.target_features {
        assert!(
            loaded
                .history
                .iter()
                .any(|row| row.features.iter().any(|f| f.key() == feature.key())),
            "target feature {} missing from history",
            feature.key().1
        );
    }
    assert_eq!(known.len(), oracle.known);
}

#[test]
fn full_history_fixture_pins_oracle() {
    let (loaded, oracle) = load();
    assert_oracle_invariants(&oracle, &loaded);
}

#[test]
fn full_history_backtest_matches_frozen_split_and_selection() {
    let (loaded, oracle) = load();
    assert_oracle_invariants(&oracle, &loaded);
    let report = affinity_backtest(&loaded.history, AffinityConfig::default());
    assert_eq!(report.status, BacktestStatus::Completed, "{report:?}");
    assert_eq!(report.usable_rows, oracle.history);
    assert_eq!(report.train_rows, oracle.split[0]);
    assert_eq!(report.validation_rows, oracle.split[1]);
    assert_eq!(report.test_rows, oracle.split[2]);
    assert!(
        report
            .validation_mae
            .is_some_and(|v| (v - oracle.validation.mae).abs() < 1e-9),
        "validation mae {:?} vs {:?}",
        report.validation_mae,
        oracle.validation.mae
    );
    assert!(
        report
            .validation_rmse
            .is_some_and(|v| (v - oracle.validation.rmse).abs() < 1e-9),
        "validation rmse {:?} vs {:?}",
        report.validation_rmse,
        oracle.validation.rmse
    );
    assert!(
        report
            .validation_half_step_mae
            .is_some_and(|v| (v - oracle.validation.half_mae).abs() < 1e-9),
        "validation half mae {:?} vs {:?}",
        report.validation_half_step_mae,
        oracle.validation.half_mae
    );
    assert!(
        report
            .test_mae
            .is_some_and(|v| (v - oracle.test.mae).abs() < 1e-9),
        "test mae {:?} vs {:?}",
        report.test_mae,
        oracle.test.mae
    );
    assert!(
        report
            .test_rmse
            .is_some_and(|v| (v - oracle.test.rmse).abs() < 1e-9),
        "test rmse {:?} vs {:?}",
        report.test_rmse,
        oracle.test.rmse
    );
    assert!(
        report
            .test_half_step_mae
            .is_some_and(|v| (v - oracle.test.half_mae).abs() < 1e-9),
        "test half mae {:?} vs {:?}",
        report.test_half_step_mae,
        oracle.test.half_mae
    );
}

#[test]
fn full_history_target_prediction_pins_winner_raw() {
    let (loaded, oracle) = load();
    assert_oracle_invariants(&oracle, &loaded);
    let pred = predict_affinity(
        &loaded.history,
        &loaded.target_id,
        &loaded.target_features,
        AffinityConfig::default(),
    );
    assert_eq!(pred.status, AffinityStatus::Ready, "{pred:?}");
    assert_eq!(pred.target_feature_count, oracle.target_count);
    assert_eq!(pred.known_feature_count, oracle.known);
    assert_eq!(pred.matching_evidence_issues, oracle.matching);
    let estimate = pred.estimate.expect("numeric estimate");
    let winner = oracle
        .comparison
        .iter()
        .find(|entry| entry.name == oracle.winner)
        .expect("winner in comparison");
    approx(estimate, winner.raw, 1e-8);
    // Display is the nearest half step: 2.98... displays as 3.0/5.
    let display = ((estimate * 2.0 + 0.5).floor() / 2.0).clamp(0.5, 5.0);
    assert_eq!(display, oracle.display as f64);
}
