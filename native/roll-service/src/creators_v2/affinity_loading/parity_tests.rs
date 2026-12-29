//! #7580 parity: affinity features read from typed ComicVine tables match the
//! legacy JSON extraction for every creator/semantic key variant.
//!
//! `legacy_*` below are literal pre-#7580 projections (the metadata_json reads
//! this change replaced). The test seeds one issue per key variant, lets the
//! normalize trigger fill the typed tables, loads affinity through the real
//! loader, and compares the resulting features. Any accepted difference is
//! listed with its reason.
//!
//! Known divergences that pre-date this PR (introduced by #7577 and #8060),
//! are not exercised by the fixtures below, and are out of scope for this
//! parity guard:
//! (a) a creator id present in both `creator_credits` and `person_credits`:
//!     legacy precedence uses a single list, while the typed path reads
//!     `comicvine_issue_entities`, which the normalize trigger fills by
//!     unioning roles across all three person lists;
//! (b) the same semantic (kind, id) under different names in different lists:
//!     legacy is first-seen-wins, while the typed path takes
//!     `comicvine_entities.name` ordered by (site_url NULLS LAST, name).
//!
//! One divergence IS exercised by the fixtures: semantic feature provenance.
//! The typed tables do not record which metadata key filled a credit, so the
//! typed path reports the constant `comicvine_issue_entities` source where
//! the legacy reference reports the originating key. That collapse shipped
//! with #7577/#8060 on `main`, so semantic parity is compared on
//! `(namespace, stable_id, display_label)`. Creator features report the
//! constant `creator-credits` source on both paths, so they are compared as
//! full `AffinityFeature` values, `source` included.

use super::*;
use crate::affinity::AffinityFeature;
use crate::test_support;
use std::collections::{BTreeMap, BTreeSet};

fn norm_role(role: &str) -> Option<String> {
    super::super::normalize_manual_role(role)
}

fn legacy_creator_features(raw: Option<&str>) -> Vec<AffinityFeature> {
    let Some(text) = raw else { return vec![] };
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(text)
    else {
        return vec![];
    };
    let mut out: BTreeSet<AffinityFeature> = BTreeSet::new();
    let mut seen: BTreeSet<(i64, Vec<String>)> = BTreeSet::new();
    for item in items {
        let Some(obj) = item.as_object() else { continue };
        let Some(external_id) = (|| {
            if let Some(i) = obj.get("id").and_then(serde_json::Value::as_i64) { return Some(i); }
            if let Some(u) = obj.get("id").and_then(serde_json::Value::as_u64) { return Some(u as i64); }
            obj.get("id").and_then(serde_json::Value::as_str)
                .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))?
                .parse().ok()
        })() else { continue };
        let Some(name) = obj.get("name").and_then(serde_json::Value::as_str).map(str::trim).filter(|n| !n.is_empty()) else { continue };
        let mut roles: BTreeSet<String> = BTreeSet::new();
        match obj.get("role") {
            Some(serde_json::Value::Array(items)) => {
                for item in items { if let Some(t) = item.as_str() { for part in t.split(',') { if let Some(n) = norm_role(part) { roles.insert(n); } } } }
            }
            Some(serde_json::Value::String(text)) => { for part in text.split(',') { if let Some(n) = norm_role(part) { roles.insert(n); } } }
            _ => {}
        }
        let roles: Vec<String> = roles.into_iter().collect();
        if !seen.insert((external_id, roles.clone())) { continue; }
        for role in roles {
            out.insert(AffinityFeature::new(
                format!("creator:{role}"),
                external_id.to_string(),
                name.to_string(),
                "creator-credits",
            ));
        }
    }
    out.into_iter().collect()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind { Character, Team, StoryArc }
impl Kind {
    fn namespace(&self) -> &'static str {
        match self { Kind::Character => "character", Kind::Team => "team", Kind::StoryArc => "story_arc" }
    }
}

fn legacy_semantic_features(sources: &[(Kind, &'static str, Option<&str>)]) -> Vec<AffinityFeature> {
    let mut credits: BTreeMap<(Kind, i64), (String, &'static str)> = BTreeMap::new();
    for &(kind, source, raw) in sources {
        let Some(text) = raw else { continue };
        let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(text) else { continue };
        for item in items {
            let Some(obj) = item.as_object() else { continue };
            let Some(id) = (|| {
                match obj.get("id")? {
                    serde_json::Value::Number(n) => n.as_i64().filter(|i| *i > 0),
                    serde_json::Value::String(t) if t.bytes().all(|b| b.is_ascii_digit()) => t.parse::<i64>().ok().filter(|i| *i > 0),
                    _ => None,
                }
            })() else { continue };
            let Some(name) = obj.get("name").and_then(serde_json::Value::as_str).map(str::trim).filter(|n| !n.is_empty()) else { continue };
            credits.entry((kind, id)).or_insert_with(|| (name.to_string(), source));
        }
    }
    credits.into_iter().map(|((kind, id), (name, source))| {
        AffinityFeature::new(kind.namespace(), id.to_string(), name, source)
    }).collect()
}

fn source<'a>(meta: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    // normalize trigger reads the array as JSON; mirror by re-serializing the value.
    // We return a leaked string for test convenience only.
    meta.get(key).map(|v| Box::leak(v.to_string().into_boxed_str()) as &str)
}

fn legacy_features_for_metadata(metadata: &serde_json::Value) -> Vec<AffinityFeature> {
    // Creator precedence mirrors creator_credits::extract_credits (canonical, legacy, raw.provider).
    let canonical = source(metadata, "creator_credits");
    let legacy = source(metadata, "person_credits");
    let raw_provider = metadata
        .get("raw_provider_payload")
        .and_then(|r| source(r, "person_credits"));
    let mut creator = legacy_creator_features(canonical);
    if creator.is_empty() { creator = legacy_creator_features(legacy); }
    if creator.is_empty() { creator = legacy_creator_features(raw_provider); }

    let semantic = legacy_semantic_features(&[
        (Kind::Character, "character_credits", source(metadata, "character_credits")),
        (Kind::Character, "characters", source(metadata, "characters")),
        (
            Kind::Character,
            "raw.character_credits",
            metadata
                .get("raw_provider_payload")
                .and_then(|r| source(r, "character_credits")),
        ),
        (
            Kind::Character,
            "raw.characters",
            metadata
                .get("raw_provider_payload")
                .and_then(|r| source(r, "characters")),
        ),
        (Kind::Team, "team_credits", source(metadata, "team_credits")),
        (Kind::Team, "teams", source(metadata, "teams")),
        (
            Kind::Team,
            "raw.team_credits",
            metadata
                .get("raw_provider_payload")
                .and_then(|r| source(r, "team_credits")),
        ),
        (
            Kind::Team,
            "raw.teams",
            metadata
                .get("raw_provider_payload")
                .and_then(|r| source(r, "teams")),
        ),
        (Kind::StoryArc, "story_arc_credits", source(metadata, "story_arc_credits")),
        (Kind::StoryArc, "story_arcs", source(metadata, "story_arcs")),
        (
            Kind::StoryArc,
            "raw.story_arc_credits",
            metadata
                .get("raw_provider_payload")
                .and_then(|r| source(r, "story_arc_credits")),
        ),
        (
            Kind::StoryArc,
            "raw.story_arcs",
            metadata
                .get("raw_provider_payload")
                .and_then(|r| source(r, "story_arcs")),
        ),
    ]);

    let mut out = BTreeSet::new();
    out.extend(creator);
    out.extend(semantic);
    out.into_iter().collect()
}

/// (issue id, external identity id, metadata) - one case per key variant.
fn variants() -> Vec<(i32, i32, serde_json::Value)> {
    vec![
        // canonical creator_credits with role normalization + dup collapse
        (98001, 97001, serde_json::json!({"creator_credits":[
            {"id":100,"name":"Mark Texeira","role":"penciller, inker, Cover Artist"},
            {"id":"100","name":"Mark Texeira","role":"penciler,inker,cover"},
            {"id":200,"name":"  Larry Hama  ","role":["writer","writer"]},
            {"id":300,"name":"No Role","role":""}
        ]})),
        // legacy person_credits fallback (no creator_credits)
        (98002, 97002, serde_json::json!({"person_credits":[
            {"id":400,"name":"Fallback Writer","role":"writer"}
        ]})),
        // raw.provider person_credits fallback
        (98003, 97003, serde_json::json!({"raw_provider_payload":{"person_credits":[
            {"id":500,"name":"Raw Writer","role":"writer"}
        ]}})),
        // canonical character_credits + teams + story_arcs
        (98004, 97004, serde_json::json!({
            "creator_credits":[{"id":100,"name":"Mark Texeira","role":"writer"}],
            "character_credits":[{"id":10,"name":"Wolverine"},{"id":"11","name":"Cyclops"}],
            "teams":[{"id":20,"name":"X-Men"}],
            "story_arcs":[{"id":30,"name":"Days of Future Past"}]
        })),
        // legacy characters / team_credits / story_arc_credits key variants
        (98005, 97005, serde_json::json!({
            "creator_credits":[{"id":100,"name":"Mark Texeira","role":"writer"}],
            "characters":[{"id":12,"name":"Storm"}],
            "team_credits":[{"id":21,"name":"Alpha Flight"}],
            "story_arc_credits":[{"id":31,"name":"Fall of the Mutants"}]
        })),
        // raw nested key variants
        (98006, 97006, serde_json::json!({
            "creator_credits":[{"id":100,"name":"Mark Texeira","role":"writer"}],
            "raw_provider_payload":{
                "characters":[{"id":13,"name":"Nightcrawler"}],
                "teams":[{"id":22,"name":"Excalibur"}],
                "story_arcs":[{"id":32,"name":"Inferno"}]
            }
        })),
        // no usable credits/entities
        (98007, 97007, serde_json::json!({"creator_credits":[{"id":1,"name":"No Role","role":""}]})),
        (98008, 97008, serde_json::json!({})),
    ]
}

/// Creator features carry the constant `creator-credits` source on both the
/// typed loader and the legacy reference, so their parity contract is full
/// `AffinityFeature` equality: identity, label and `source` provenance.
fn creator_features_for_compare(features: &[AffinityFeature]) -> BTreeSet<AffinityFeature> {
    features
        .iter()
        .filter(|f| f.namespace.starts_with("creator:"))
        .cloned()
        .collect()
}

/// Semantic features match on identity and label only: the typed tables do
/// not record which metadata key filled a credit, so the typed path reports
/// the constant `comicvine_issue_entities` source where the legacy reference
/// reports the originating key (accepted divergence, module header).
fn semantic_identity_for_compare(
    features: &[AffinityFeature],
) -> BTreeSet<(String, String, String)> {
    features
        .iter()
        .filter(|f| !f.namespace.starts_with("creator:"))
        .map(|f| (f.namespace.clone(), f.stable_id.clone(), f.display_label.clone()))
        .collect()
}

#[tokio::test]
async fn affinity_features_match_json_reference_for_every_key_variant() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = crate::db::checkout(&state).await.expect("parity connection");

    // One owner, one thread, one issue per variant. Each issue is rated and
    // mapped to a confirmed comicvine identity whose metadata_json exercises a
    // distinct key variant. The normalize trigger fills typed tables.
    conn.batch_execute(
        "INSERT INTO users (id, username) VALUES (9750, 'affinity-parity')
         ON CONFLICT (id) DO NOTHING;
         INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
         VALUES (9751, 9750, 'Parity Series', 0, 1, 'active', 20)
         ON CONFLICT (id) DO NOTHING;",
    )
    .await
    .expect("seed base");

    for (issue_id, ext_id, metadata) in variants() {
        let ext = metadata.to_string();
        let issue_num = issue_id.to_string();
        conn.execute(
            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
             VALUES ($1, 9751, $2, 'read', NOW(), $1)
             ON CONFLICT (id) DO NOTHING",
            &[&issue_id, &issue_num],
        )
        .await
        .expect("seed issue");
        conn.execute(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ($1::int, 'comicvine', 'issue', $1::text, $2::text::json, NOW(), NOW())
             ON CONFLICT (id) DO UPDATE SET metadata_json = EXCLUDED.metadata_json, updated_at = NOW()",
            &[&ext_id, &ext],
        )
        .await
        .expect("seed identity");
        conn.execute(
            "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at)
             VALUES ($1, $2, 'confirmed', NOW(), NOW())
             ON CONFLICT (issue_id, external_identity_id) DO NOTHING",
            &[&issue_id, &ext_id],
        )
        .await
        .expect("seed mapping");
        conn.execute(
            "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id)
             VALUES ('rate', '2024-06-01T00:00:00Z', 9751, $1, 4.0, 9750)",
            &[&issue_id],
        )
        .await
        .expect("seed rating event");
    }
    drop(conn);

    for (issue_id, _ext_id, metadata) in variants() {
        let input = load_creator_affinity_input(&state, 9750, i64::from(issue_id))
            .await
            .unwrap_or_else(|e| panic!("load affinity for issue {issue_id}: {e:?}"));
        assert!(input.target_owned, "issue {issue_id} should be owned");

        let expected = legacy_features_for_metadata(&metadata);

        // Creator features are compared in full, `source` included: both
        // paths report the constant `creator-credits` provenance. Semantic
        // features are compared on (namespace, stable_id, display_label)
        // because the typed path collapses the originating metadata key into
        // the constant `comicvine_issue_entities` source (module header).
        assert_eq!(
            creator_features_for_compare(&input.target_features),
            creator_features_for_compare(&expected),
            "creator feature parity (full, source included) failed for issue {issue_id} metadata={metadata}"
        );
        assert_eq!(
            semantic_identity_for_compare(&input.target_features),
            semantic_identity_for_compare(&expected),
            "semantic identity parity failed for issue {issue_id} metadata={metadata}"
        );
    }
}
