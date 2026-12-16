//! Full-history regression for #7024's binding fixtures: the frozen
//! 3,366-row Wolverine #65 canonical matrix exercises the real model core
//! (post-canonicalization input, not raw DB rows). Adequate matching evidence
//! (1,349 issues, all 18 target features known) must produce a real learned
//! prediction, never the 3.5 default fallback; the estimate is half-star
//! rounded for display. Model selection itself is data-driven and may differ
//! from the frozen `semantic_mean_equal` reference, which is a frozen
//! reference, not a hardcoded production choice (#7185 README).

use super::*;

fn approx(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

fn load_history(data: &serde_json::Value) -> Vec<RatedIssue> {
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
    history
}

fn target_features(data: &serde_json::Value) -> Vec<AffinityFeature> {
    let namespaces: Vec<String> = data["feature_namespaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    data["target_feature_indices"]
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
        .collect()
}

fn load_fixture() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../tests/fixtures/affinity/wolverine_65_full_affinity.json"
    ))
    .unwrap()
}

#[test]
fn wolverine_65_full_history_adequate_evidence_predicts_not_fallback() {
    let data = load_fixture();
    let history = load_history(&data);
    let target = target_features(&data);

    let prediction = predict_affinity(
        &history,
        "wolverine-65",
        &target,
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
