use super::*;
use crate::affinity::FeatureOrigin;
use crate::creators_v2::normalize_manual_role;
use crate::creators_v2::tag_features::AffinityTagSource;

fn tag(id: i32, name: &str) -> AffinityTag {
    let assigned_at = chrono::DateTime::from_timestamp(1_700_000_000 + i64::from(id), 0).unwrap();
    AffinityTag {
        id,
        normalized_name: normalize_name(name),
        scope: "global".to_string(),
        sources: BTreeSet::from([AffinityTagSource {
            target_type: "Issue".to_string(),
            target_id: id,
            assigned_at,
        }]),
    }
}

fn tag_feature(namespace: &str, stable_id: &str, label: &str, id: i32) -> AffinityFeature {
    AffinityFeature::from_tag(
        namespace,
        stable_id,
        label,
        format!("tag:{id}"),
        1_700_000_000 + i64::from(id),
    )
}

fn provider(namespace: &str, stable_id: &str, label: &str) -> AffinityFeature {
    AffinityFeature::new(namespace, stable_id, label, "provider-meta")
}

#[test]
fn policy_table_classifies_semantic_admin_and_unknown() {
    let cases: Vec<(&str, TagClass)> = vec![
        (
            "character:wolverine",
            TagClass::Semantic {
                namespace: "character".into(),
                name: "wolverine".into(),
            },
        ),
        (
            "team:x-men",
            TagClass::Semantic {
                namespace: "team".into(),
                name: "x-men".into(),
            },
        ),
        (
            "story_arc:weapon x",
            TagClass::Semantic {
                namespace: "story_arc".into(),
                name: "weapon x".into(),
            },
        ),
        (
            "creator:cover artist:mark texeira",
            TagClass::Semantic {
                namespace: "creator:cover".into(),
                name: "mark texeira".into(),
            },
        ),
        (
            "creator:penciller:mark texeira",
            TagClass::Semantic {
                namespace: "creator:penciler".into(),
                name: "mark texeira".into(),
            },
        ),
        (
            "moody",
            TagClass::Semantic {
                namespace: "custom".into(),
                name: "moody".into(),
            },
        ),
        ("physical:floppy", TagClass::Administrative),
        ("unreleased:next issue", TagClass::Administrative),
        ("release:2027", TagClass::Administrative),
        ("progress:halfway", TagClass::Administrative),
        ("roll:excluded", TagClass::Administrative),
        ("exclude:spoilers", TagClass::Administrative),
        ("mystery:thing", TagClass::Unknown),
        ("creator:writer", TagClass::Unknown),
        ("creator::name", TagClass::Unknown),
        ("character:", TagClass::Unknown),
        // Bare operational labels are excluded even though colonless
        // content otherwise participates as custom.
        ("physical", TagClass::Unknown),
        ("physical comics", TagClass::Unknown),
        ("unreleased comics", TagClass::Unknown),
        // Genuine unprefixed content is preserved, including a label
        // that happens to start with an administrative word.
        (
            "moody",
            TagClass::Semantic {
                namespace: "custom".into(),
                name: "moody".into(),
            },
        ),
        (
            "physical comedy",
            TagClass::Semantic {
                namespace: "custom".into(),
                name: "physical comedy".into(),
            },
        ),
    ];
    for (raw, expected) in cases {
        assert_eq!(
            classify_tag(&normalize_name(raw), normalize_manual_role),
            expected,
            "{raw}"
        );
    }
}

#[test]
fn local_unique_match_proves_identity() {
    let local = vec![provider("character", "9001", "Wolverine")];
    let index = ProviderIdentityIndex::build(local.iter());
    let out = tag_features_for_issue(
        &[tag(7, "character:wolverine")],
        &local,
        &index,
        normalize_manual_role,
    );
    assert_eq!(out, vec![tag_feature("character", "9001", "Wolverine", 7)]);
}

#[test]
fn ambiguous_names_stay_distinct_without_double_vote() {
    // Two provider ids share the label locally and globally: no proof.
    let local = vec![
        provider("character", "9001", "Wolverine"),
        provider("character", "9002", "Wolverine"),
    ];
    let index = ProviderIdentityIndex::build(local.iter());
    let out = tag_features_for_issue(
        &[tag(7, "character:wolverine")],
        &local,
        &index,
        normalize_manual_role,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].namespace, "character");
    assert_eq!(out[0].stable_id, "tag:wolverine");
    assert_eq!(out[0].source, "tag:7");
    // Merging keeps provider features and the tag's own identity apart.
    let merged = merge_tag_features(local, out);
    assert_eq!(merged.len(), 3);
}

#[test]
fn global_unique_match_proves_identity_across_issues() {
    let local: Vec<AffinityFeature> = Vec::new();
    let elsewhere = [provider("character", "9001", "Wolverine")];
    let index = ProviderIdentityIndex::build(elsewhere.iter());
    let out = tag_features_for_issue(
        &[tag(9, "character:wolverine")],
        &local,
        &index,
        normalize_manual_role,
    );
    assert_eq!(out[0].stable_id, "9001");
    assert_eq!(out[0].source, "tag:9");
}

#[test]
fn namespaces_never_merge_across_kinds() {
    // A team named Wolverine does not prove a character tag.
    let local = vec![provider("team", "20", "Wolverine")];
    let index = ProviderIdentityIndex::build(local.iter());
    let out = tag_features_for_issue(
        &[tag(3, "character:wolverine")],
        &local,
        &index,
        normalize_manual_role,
    );
    assert_eq!(out[0].stable_id, "tag:wolverine");
}

#[test]
fn creator_role_tag_dedupes_against_credit_feature() {
    let local = vec![provider("creator:writer", "100", "Writer One")];
    let index = ProviderIdentityIndex::build(local.iter());
    let merged = merge_tag_features(
        local.clone(),
        tag_features_for_issue(
            &[tag(5, "creator:writer:writer one")],
            &local,
            &index,
            normalize_manual_role,
        ),
    );
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].source, "provider-meta+tag:5");
    // One identity, both origins; the provider path is always available so
    // the merged feature carries no as-of tag gate.
    assert_eq!(
        merged[0].origin,
        FeatureOrigin::PROVIDER.merged(FeatureOrigin::TAG)
    );
    assert_eq!(merged[0].assigned_at, None);
}

#[test]
fn administrative_and_unknown_tags_contribute_nothing() {
    let out = tag_features_for_issue(
        &[
            tag(1, "physical:floppy"),
            tag(2, "mystery:thing"),
            tag(3, "roll:excluded"),
        ],
        &[],
        &ProviderIdentityIndex::default(),
        normalize_manual_role,
    );
    assert!(out.is_empty());
}

#[test]
fn unprefixed_custom_tag_participates_without_mapping() {
    let out = tag_features_for_issue(
        &[tag(4, "Moody")],
        &[],
        &ProviderIdentityIndex::default(),
        normalize_manual_role,
    );
    assert_eq!(out, vec![tag_feature("custom", "tag:moody", "moody", 4)]);
}

#[test]
fn earliest_effective_assignment_time_wins() {
    let mut inherited = tag(6, "Moody");
    inherited.sources.insert(AffinityTagSource {
        target_type: "Thread".to_string(),
        target_id: 1,
        assigned_at: chrono::DateTime::from_timestamp(1_600_000_000, 0).unwrap(),
    });
    let out = tag_features_for_issue(
        &[inherited],
        &[],
        &ProviderIdentityIndex::default(),
        normalize_manual_role,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].assigned_at, Some(1_600_000_000));
    assert_eq!(out[0].origin, FeatureOrigin::TAG);
}
