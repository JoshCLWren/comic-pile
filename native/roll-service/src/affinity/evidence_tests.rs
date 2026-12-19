//! Namespace-neutral feature groups and signed evidence (#7172).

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

#[test]
fn namespace_labels_are_neutral_and_readable() {
    assert_eq!(
        super::groups::namespace_display_label("creator:writer"),
        "Creator Writer"
    );
    assert_eq!(super::groups::namespace_display_label("custom"), "Custom");
    assert_eq!(
        super::groups::namespace_display_label("story_arc"),
        "Story Arc"
    );
    assert_eq!(
        super::groups::namespace_display_label("character"),
        "Character"
    );
}

#[test]
fn creator_only_issue_reports_one_group_and_evidence() {
    let writer = feat("creator:writer", "person:a");
    let mut history: Vec<_> = [5.0, 5.0, 4.0]
        .into_iter()
        .enumerate()
        .map(|(i, rating)| row(&format!("i{i}"), rating, i as i64, vec![writer.clone()]))
        .collect();
    history.push(row("unrelated", 2.0, 30, vec![]));
    let pred = predict_affinity(&history, "target", &[writer], test_cfg());
    assert_eq!(pred.status, AffinityStatus::Ready);
    assert_eq!(pred.feature_groups.len(), 1);
    let group = &pred.feature_groups[0];
    assert_eq!(group.namespace, "creator:writer");
    assert_eq!(group.display_label, "Creator Writer");
    assert_eq!(group.sources, vec!["test".to_string()]);
    assert_eq!(group.known_features, 1);
    assert_eq!(group.total_features, 1);
    assert_eq!(group.coverage, 1.0);
    assert_eq!(pred.contributions.len(), 1);
    assert_eq!(pred.contributions[0].sample_size, 3);
    assert_eq!(pred.contributions[0].shrinkage, 2.0);
    assert!(pred.contributions[0].effect > 0.0);
}

#[test]
fn tag_only_unmapped_issue_reports_neutral_group_and_evidence() {
    let tag = AffinityFeature::from_tag("custom", "tag:moody", "moody", "tag:9", 10);
    let mut history: Vec<_> = [5.0, 5.0, 4.0]
        .into_iter()
        .enumerate()
        .map(|(i, rating)| row(&format!("t{i}"), rating, i as i64 + 20, vec![tag.clone()]))
        .collect();
    history.push(row("unrelated", 2.0, 30, vec![]));
    let pred = predict_affinity(&history, "target", &[tag], test_cfg());
    assert_eq!(pred.status, AffinityStatus::Ready);
    assert_eq!(pred.feature_groups.len(), 1);
    let group = &pred.feature_groups[0];
    assert_eq!(group.namespace, "custom");
    assert_eq!(group.display_label, "Custom");
    assert_eq!(group.sources, vec!["tag:9".to_string()]);
    assert_eq!(group.known_features, 1);
    assert_eq!(group.total_features, 1);
    assert_eq!(group.coverage, 1.0);
    assert_eq!(pred.contributions.len(), 1);
    let contribution = &pred.contributions[0];
    assert_eq!(contribution.namespace, "custom");
    assert_eq!(contribution.sample_size, 3);
    assert_eq!(contribution.shrinkage, 2.0);
    assert!(contribution.effect > 0.0 && contribution.contribution > 0.0);
}

#[test]
fn mixed_issue_groups_each_namespace_and_counts_coverage() {
    let writer = feat("creator:writer", "person:a");
    let tag = AffinityFeature::from_tag("custom", "tag:moody", "moody", "tag:9", 10);
    let unknown = feat("character", "char:unknown");
    let mut history: Vec<_> = [5.0, 5.0, 4.0, 4.0]
        .into_iter()
        .enumerate()
        .map(|(i, rating)| {
            row(
                &format!("m{i}"),
                rating,
                i as i64,
                vec![writer.clone(), tag.clone()],
            )
        })
        .collect();
    history.push(row("unrelated", 2.0, 30, vec![]));
    let target = vec![writer, tag, unknown];
    let pred = predict_affinity(&history, "target", &target, test_cfg());
    assert_eq!(pred.status, AffinityStatus::Ready);
    assert_eq!(pred.target_feature_count, 3);
    assert_eq!(pred.known_feature_count, 2);
    let namespaces: Vec<&str> = pred
        .feature_groups
        .iter()
        .map(|g| g.namespace.as_str())
        .collect();
    assert_eq!(namespaces, vec!["character", "creator:writer", "custom"]);
    let character = &pred.feature_groups[0];
    assert_eq!(character.known_features, 0);
    assert_eq!(character.total_features, 1);
    assert_eq!(character.coverage, 0.0);
    for group in &pred.feature_groups[1..] {
        assert_eq!(group.known_features, 1);
        assert_eq!(group.total_features, 1);
        assert_eq!(group.coverage, 1.0);
    }
    assert_eq!(pred.contributions.len(), 2);
    for contribution in &pred.contributions {
        assert_eq!(contribution.sample_size, 4);
        assert_eq!(contribution.shrinkage, 2.0);
        assert!(contribution.contribution > 0.0);
    }
}

#[test]
fn same_namespace_combines_distinct_known_and_unknown_identities() {
    let known = AffinityFeature::new("creator:writer", "person:a", "Writer A", "provider:a");
    let unknown = AffinityFeature::new("creator:writer", "person:b", "Writer B", "provider:b");
    let mut history: Vec<_> = [5.0, 5.0, 4.0]
        .into_iter()
        .enumerate()
        .map(|(i, rating)| row(&format!("i{i}"), rating, i as i64, vec![known.clone()]))
        .collect();
    history.push(row("unrelated", 2.0, 30, vec![]));
    let target = [known.clone(), unknown, known];

    let pred = predict_affinity(&history, "target", &target, test_cfg());
    assert_eq!(pred.status, AffinityStatus::Ready);
    assert_eq!(pred.feature_groups.len(), 1);
    let group = &pred.feature_groups[0];
    assert_eq!(group.namespace, "creator:writer");
    assert_eq!(group.known_features, 1);
    assert_eq!(group.total_features, 2);
    assert_eq!(group.coverage, 0.5);
    assert_eq!(
        group.sources,
        vec!["provider:a".to_string(), "provider:b".to_string()]
    );
    assert_eq!(pred.contributions.len(), 1);
    assert_eq!(pred.contributions[0].stable_id, "person:a");
}
