use super::*;
use crate::creators_v2::normalize_manual_role;
use chrono::TimeZone;

fn tag(id: i32, name: &str) -> AffinityTag {
    AffinityTag {
        id,
        normalized_name: normalize_name(name),
        scope: "global".to_string(),
        sources: BTreeSet::new(),
    }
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
    assert_eq!(
        out,
        vec![AffinityFeature::new(
            "character",
            "9001",
            "Wolverine",
            "tag:7"
        )]
    );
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
    assert_eq!(
        out,
        vec![AffinityFeature::new(
            "custom",
            "tag:moody",
            "moody",
            "tag:4"
        )]
    );
}

#[test]
fn tag_features_carry_their_assignment_time() {
    let source = crate::creators_v2::tag_features::AffinityTagSource {
        target_type: "issue".to_string(),
        target_id: 1,
        assigned_at: *chrono::Utc
            .timestamp_opt(1234, 0)
            .single()
            .expect("valid timestamp"),
    };
    let tagged = AffinityTag {
        id: 7,
        normalized_name: "moody".to_string(),
        scope: "global".to_string(),
        sources: BTreeSet::from([source]),
    };
    let out = tag_features_for_issue(
        &[tagged],
        &[],
        &ProviderIdentityIndex::default(),
        normalize_manual_role,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].assigned_at, Some(1234));
}

#[test]
fn merged_tag_keeps_the_earliest_assignment_time() {
    let local = vec![provider("character", "9001", "Wolverine")];
    let index = ProviderIdentityIndex::build(local.iter());
    let source = crate::creators_v2::tag_features::AffinityTagSource {
        target_type: "issue".to_string(),
        target_id: 1,
        assigned_at: *chrono::Utc
            .timestamp_opt(1234, 0)
            .single()
            .expect("valid timestamp"),
    };
    let tagged = AffinityTag {
        id: 7,
        normalized_name: "character:wolverine".to_string(),
        scope: "global".to_string(),
        sources: BTreeSet::from([source]),
    };
    let merged = merge_tag_features(
        local,
        tag_features_for_issue(
            &[tagged],
            &[],
            &index,
            normalize_manual_role,
        ),
    );
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].assigned_at, Some(1234));
}
