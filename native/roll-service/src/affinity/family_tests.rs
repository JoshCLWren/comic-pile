//! Paired feature-family comparison tests (#7171): identical folds, validation-
//! only selection, tag timing, strata and bounded interactions.

use std::collections::BTreeSet;

use super::engine::{chronological, prepare};
use super::selection::chronological_split;
use super::*;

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
        read_status: IssueReadStatus::Unknown,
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

/// A tag-derived feature with an explicit assignment time.
fn tag_feat(name: &str, assigned_at: i64) -> AffinityFeature {
    AffinityFeature::from_tag(
        "custom",
        format!("tag:{name}"),
        name,
        format!("tag:{name}"),
        assigned_at,
    )
}

// --- #7171: paired feature-family comparison -------------------------------

/// Ratings driven by a tag, with no creator features at all: the creator
/// family can only be the personal mean, so tags must be allowed to win.
fn tag_signal_history() -> Vec<RatedIssue> {
    (0..90i64)
        .map(|i| {
            let good = i % 2 == 0;
            row(
                &format!("issue-{i}"),
                if good { 5.0 } else { 1.0 },
                i,
                vec![tag_feat(if good { "good" } else { "bad" }, 0)],
            )
        })
        .collect()
}

/// Ratings driven by a creator, with a unique noise tag per row so the tag
/// family cannot generalize to any held-out row.
fn creator_signal_history() -> Vec<RatedIssue> {
    (0..90i64)
        .map(|i| {
            let good = i % 2 == 0;
            row(
                &format!("issue-{i}"),
                if good { 5.0 } else { 1.0 },
                i,
                vec![
                    feat("creator:writer", if good { "w-good" } else { "w-bad" }),
                    tag_feat(&format!("noise-{i}"), i),
                ],
            )
        })
        .collect()
}

fn family_of(comparison: &FamilyComparison, family: FeatureFamily) -> FamilyBacktest {
    comparison
        .families
        .iter()
        .find(|entry| entry.family == family)
        .unwrap_or_else(|| panic!("family {} not reported", family.label()))
        .clone()
}

#[test]
fn paired_families_share_folds_and_primary_metrics_come_from_the_winner() {
    let report = affinity_backtest(&creator_signal_history(), test_cfg());
    assert_eq!(report.status, BacktestStatus::Completed);
    assert_eq!(report.retrospective.families.len(), 4);
    let counts: BTreeSet<(usize, usize, usize)> = report
        .retrospective
        .families
        .iter()
        .map(|family| (family.train_rows, family.validation_rows, family.test_rows))
        .collect();
    assert_eq!(counts.len(), 1, "every family must see identical folds");
    assert_eq!(
        counts.into_iter().next(),
        Some((report.train_rows, report.validation_rows, report.test_rows))
    );
    let winner = family_of(&report.retrospective, report.selected_family);
    assert_eq!(report.selected_model, winner.selected_model);
    assert_eq!(report.pooling, winner.pooling);
    assert_eq!(report.validation_mae, winner.validation_mae);
    assert_eq!(report.test_mae, winner.test_mae);
    assert_eq!(report.test_rmse, winner.test_rmse);
    assert_eq!(report.test_coverage, winner.test_coverage);
}

#[test]
fn tag_only_history_can_be_selected_when_creator_evidence_is_absent() {
    let history = tag_signal_history();
    let report = affinity_backtest(&history, test_cfg());
    assert_eq!(report.status, BacktestStatus::Completed);
    assert_eq!(report.selected_family, FeatureFamily::TagOnly);
    let tag = family_of(&report.retrospective, FeatureFamily::TagOnly);
    let creator = family_of(&report.retrospective, FeatureFamily::CreatorOnly);
    assert!(
        tag.validation_mae.unwrap() < creator.validation_mae.unwrap(),
        "tag family must win on validation: {tag:?} vs {creator:?}"
    );
    let prediction = predict_affinity(&history, "target", &[tag_feat("good", 0)], test_cfg());
    assert_eq!(prediction.status, AffinityStatus::Ready);
    assert_eq!(prediction.selected_family, FeatureFamily::TagOnly);
    assert!(prediction
        .contributions
        .iter()
        .any(|c| c.namespace == "custom" && c.contribution > 0.0));
}

#[test]
fn tags_that_do_not_generalize_keep_the_creator_model() {
    let report = affinity_backtest(&creator_signal_history(), test_cfg());
    assert_eq!(report.selected_family, FeatureFamily::CreatorOnly);
    assert!(!matches!(
        report.selected_model,
        SelectedModel::TagMeanRidge | SelectedModel::TagExtremaRidge
    ));
    let creator = family_of(&report.retrospective, FeatureFamily::CreatorOnly);
    let tag = family_of(&report.retrospective, FeatureFamily::TagOnly);
    assert!(
        creator.validation_mae.unwrap() <= tag.validation_mae.unwrap(),
        "creator family must not lose to non-generalizing tags: {creator:?} vs {tag:?}"
    );
}

#[test]
fn as_of_rating_excludes_tags_assigned_after_the_rating() {
    let mut history = Vec::new();
    for i in 0..40i64 {
        let good = i % 2 == 0;
        let mut features = vec![tag_feat("early", 0)];
        if good {
            // Assigned long after every rating: retrospective-only.
            features.push(tag_feat("late", 10_000));
        }
        history.push(row(
            &format!("issue-{i}"),
            if good { 5.0 } else { 1.0 },
            i,
            features,
        ));
    }
    let report = affinity_backtest(&history, test_cfg());
    assert_eq!(report.retrospective.timing, TagTiming::Retrospective);
    assert_eq!(report.as_of_rating.timing, TagTiming::AsOfRating);
    assert_eq!(report.retrospective.timing.label(), "retrospective");
    assert_eq!(
        report.as_of_rating.timing.label(),
        "as_of_rating_tags_provider_metadata_retrospective"
    );
    let retrospective = family_of(&report.retrospective, FeatureFamily::TagOnly);
    let as_of = family_of(&report.as_of_rating, FeatureFamily::TagOnly);
    assert!(retrospective.train_feature_identities >= 2);
    // The late tag is invisible as of every rating; the early one remains.
    assert_eq!(as_of.train_feature_identities, 1);
    assert!(
        as_of.validation_mae.unwrap() > retrospective.validation_mae.unwrap(),
        "dropping the leaked tag must not improve validation error"
    );
}

#[test]
fn family_strata_report_evidence_namespace_and_read_status() {
    let mut history = Vec::new();
    for i in 0..60i64 {
        let good = i % 2 == 0;
        let creator = feat("creator:writer", if good { "w-good" } else { "w-bad" });
        let tag = tag_feat(if good { "good" } else { "bad" }, 0);
        let features = match i % 4 {
            0 => vec![creator],
            1 => vec![tag],
            2 => vec![creator, tag],
            _ => Vec::new(),
        };
        let mut issue = row(
            &format!("issue-{i}"),
            if good { 5.0 } else { 1.0 },
            i,
            features,
        );
        issue.read_status = if i % 3 == 0 {
            IssueReadStatus::Unread
        } else {
            IssueReadStatus::Read
        };
        history.push(issue);
    }
    let report = affinity_backtest(&history, test_cfg());
    let combined = family_of(&report.retrospective, FeatureFamily::Combined);
    let rows = |dimension: StratumDimension, value: &str| -> usize {
        combined
            .strata
            .iter()
            .filter(|stratum| stratum.dimension == dimension && stratum.value == value)
            .map(|stratum| stratum.validation_rows + stratum.test_rows)
            .sum()
    };
    let held_out = report.validation_rows + report.test_rows;
    assert_eq!(
        rows(StratumDimension::ReadStatus, "read") + rows(StratumDimension::ReadStatus, "unread"),
        held_out
    );
    assert!(rows(StratumDimension::ReadStatus, "read") > 0);
    assert!(rows(StratumDimension::ReadStatus, "unread") > 0);
    assert!(rows(StratumDimension::Namespace, "creator:writer") > 0);
    assert!(rows(StratumDimension::Namespace, "custom") > 0);
    for evidence in ["creator_and_tag", "creator_only", "tag_only", "neither"] {
        // Every bucket is present with a typed row count, never a fake zero.
        assert!(
            combined
                .strata
                .iter()
                .any(|s| s.dimension == StratumDimension::EvidenceAvailability
                    && s.value == evidence),
            "missing evidence stratum {evidence}"
        );
    }
}

#[test]
fn family_selection_ignores_the_test_fold() {
    let history = tag_signal_history();
    let first = affinity_backtest(&history, test_cfg());
    let cfg = test_cfg();
    let (rows, _) = prepare(&history, None, &cfg);
    let ordered = chronological(&rows);
    let (_, val_end) = chronological_split(&ordered).expect("chronological split");
    let test_issues: BTreeSet<String> = ordered[val_end..]
        .iter()
        .map(|row| row.issue_id.clone())
        .collect();
    let mut changed = history.clone();
    for issue in &mut changed {
        if test_issues.contains(&issue.issue_id) {
            issue.rating = 6.0 - issue.rating;
        }
    }
    let second = affinity_backtest(&changed, cfg);
    let selection =
        |report: &BacktestReport| -> Vec<(FeatureFamily, SelectedModel, Option<f64>, Option<f64>)> {
            report
                .retrospective
                .families
                .iter()
                .map(|family| {
                    (
                        family.family,
                        family.selected_model.clone(),
                        family.validation_mae,
                        family.validation_coverage,
                    )
                })
                .collect()
        };
    assert_eq!(selection(&first), selection(&second));
    assert!(first
        .retrospective
        .families
        .iter()
        .zip(&second.retrospective.families)
        .any(|(a, b)| a.test_mae != b.test_mae));
}

#[test]
fn interaction_columns_are_gated_by_distinct_historical_support() {
    let history = |paired: usize| -> Vec<RatedIssue> {
        (0..60i64)
            .map(|i| {
                let mut features = vec![feat("creator:writer", "w1")];
                if (i as usize) < paired {
                    features.push(tag_feat("t1", 0));
                }
                row(&format!("issue-{i}"), 3.0, i, features)
            })
            .collect()
    };
    // 30 co-occurrences: one bounded interaction pair is evaluated.
    let supported = affinity_backtest(&history(30), test_cfg());
    assert_eq!(
        family_of(&supported.retrospective, FeatureFamily::Combined).interaction_pairs,
        1
    );
    // Only 3 co-occurrences: below the distinct-support gate, no expansion.
    let sparse = affinity_backtest(&history(3), test_cfg());
    assert_eq!(
        family_of(&sparse.retrospective, FeatureFamily::Combined).interaction_pairs,
        0
    );
}

#[test]
fn interaction_candidate_inherits_the_validation_selected_pooling() {
    // A large neutral cast dilutes Mean pooling, so the combined family's
    // base winner selects SignedExtrema. The interleaved hero+tag rows
    // carry a super-additive joint signal with distinct historical
    // support, so the bounded interaction candidate wins validation —
    // but only when evaluated under the same pooling the base winner
    // selected. A hardcoded Mean on the augmented side makes the gate
    // compare interaction-plus-Mean against base-plus-SignedExtrema and
    // rejects a genuinely justified interaction here.
    let cast: Vec<AffinityFeature> = (0..30).map(|i| feat("cast", &format!("c{i}"))).collect();
    let hero = || feat("cast", "hero");
    let villain = || feat("cast", "villain");
    let t1 = || tag_feat("t1", 0);
    let mut history = Vec::new();
    let mut t = 0i64;
    let mut push = |history: &mut Vec<RatedIssue>, rating: f64, features: Vec<AffinityFeature>| {
        history.push(row(&format!("issue-{t}"), rating, t, features));
        t += 1;
    };
    // Interleaved patterns so every fold carries every pattern: A = hero
    // and tag together (5.0), B = hero alone (4.0), C = tag alone (4.0),
    // D = villain (1.0), E = neutral cast (3.0). The joint A rating is
    // super-additive: neither marginal column separates A from B/C.
    for _ in 0..10 {
        for pattern in 0..5 {
            let mut features = cast.clone();
            match pattern {
                0 => {
                    features.push(hero());
                    features.push(t1());
                    push(&mut history, 5.0, features);
                }
                1 => {
                    features.push(hero());
                    push(&mut history, 4.0, features);
                }
                2 => {
                    features.push(t1());
                    push(&mut history, 4.0, features);
                }
                3 => {
                    features.push(villain());
                    push(&mut history, 1.0, features);
                }
                _ => push(&mut history, 3.0, features),
            }
        }
    }
    let report = affinity_backtest(&history, test_cfg());
    let combined = family_of(&report.retrospective, FeatureFamily::Combined);
    assert!(
        combined.interaction_pairs >= 1,
        "the support gate must admit the creator-by-tag pair: {combined:?}"
    );
    assert_eq!(
        combined.pooling,
        Pooling::SignedExtrema,
        "the interaction outcome must carry the validation-selected \
         pooling instead of a hardcoded Mean"
    );
    assert_eq!(
        combined.selected_model,
        SelectedModel::CombinedInteractionRidge,
        "a validation-justified interaction must replace the base \
         candidate when both are pooled identically"
    );
    // The winning family's outcome flows into the primary report fields.
    assert_eq!(report.selected_family, FeatureFamily::Combined);
    assert_eq!(
        report.selected_model,
        SelectedModel::CombinedInteractionRidge
    );
    assert_eq!(report.pooling, Pooling::SignedExtrema);
}

#[test]
fn two_readers_with_different_signals_select_different_families() {
    let creator_reader = affinity_backtest(&creator_signal_history(), test_cfg());
    let tag_reader = affinity_backtest(&tag_signal_history(), test_cfg());
    assert_eq!(creator_reader.selected_family, FeatureFamily::CreatorOnly);
    assert_eq!(tag_reader.selected_family, FeatureFamily::TagOnly);
    // The same fold construction serves both readers; only the features
    // and therefore the selected family differ.
    assert_eq!(creator_reader.train_rows, tag_reader.train_rows);
    assert_eq!(creator_reader.validation_rows, tag_reader.validation_rows);
    assert_eq!(creator_reader.test_rows, tag_reader.test_rows);
}
