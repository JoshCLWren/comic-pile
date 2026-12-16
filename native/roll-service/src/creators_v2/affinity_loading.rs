//! DB-backed creator feature loading for the affinity core (#7023 slices 2–3).
//!
//! Loads a scoped population — the reader's rated canonical issues, the
//! requested target, and owned copies sharing the target's confirmed
//! identity — with the same set-based credit/rating query shapes and
//! the same identity dedupe folding the full creators library loader
//! uses (see `scoped`). This module maps that snapshot onto the pure
//! core's input types. The scoped population keeps the per-request
//! path off the reader's whole unfiltered library: the core fits on
//! rated history plus one target, and nothing else is read.
//!
//! Mapping: one feature per (credit, normalized role). The namespace is
//! `creator:{role}` (e.g. `creator:writer`), the stable identity is the
//! numeric creator id (`CreatorCredit.external_id`, the same identity
//! the summaries API keys on), the display label is the credit's name,
//! and the source provenance is `creator-credits`. Semantic credits map
//! by kind instead: namespaces `character`, `team` and `story_arc` with
//! stable provider ids and the metadata key they were read from as
//! provenance (see `semantic_credits`). Roles share the
//! existing `normalize_manual_role` normalization (`cover artist` →
//! `cover`, `penciller` → `penciler`), so the same person under two
//! roles is two distinct features and two namespaces may reuse a label
//! without merging. Rated issues without any credit evidence map to a
//! history row with no features — missing metadata stays missing, never
//! a fabricated zero-effect credit.
//!
//! Ownership: every read is scoped to the requesting reader. A target
//! issue the reader does not own (or that does not exist) resolves to
//! empty target features, its own id and `target_owned = false` (the
//! API maps that to 404 with no existence leak); an owned target with
//! sparse history still reaches the core, which reports the typed
//! insufficient states.

mod scoped;

pub use super::tag_features::{AffinityTag, AffinityTagSource};

use super::{
    normalize_manual_role, query_error, semantic_credits::SemanticCredit, CreatorCredit,
    CreatorLibrary,
};
use crate::{
    affinity::{predict_affinity, AffinityConfig, AffinityFeature, AffinityPrediction, RatedIssue},
    db::checkout,
    ApiError, AppState,
};
use std::collections::{BTreeSet, HashMap};

/// Core inputs for one reader and one exact target issue, loaded from the
/// database. The core decides sufficiency; this loader never invents
/// features or ratings.
#[derive(Debug, Clone, PartialEq)]
pub struct CreatorAffinityInput {
    /// One row per canonical rated issue (latest authoritative rating),
    /// sorted by rating time then issue id.
    pub history: Vec<RatedIssue>,
    /// Canonical target issue id (a suppressed duplicate resolves to its
    /// canonical copy), or the requested id when not owned by the reader.
    pub target_issue_id: String,
    /// The target's creator-role features; empty when the target carries
    /// no confirmed/manual credits or is not the reader's issue.
    pub target_features: Vec<AffinityFeature>,
    /// Owner-visible tags of the canonical rated and target issues, with
    /// all distinct inheritance sources. Loading does not classify or score them.
    pub tags_by_issue: HashMap<i64, Vec<AffinityTag>>,
    /// Whether the requested target is a live issue owned by the reader
    /// (through its canonical copy). False for foreign, nonexistent or
    /// merged-away targets — callers must not distinguish those cases.
    pub target_owned: bool,
}

impl CreatorAffinityInput {
    /// Run the pure affinity core over this loaded input.
    pub fn predict(&self, config: AffinityConfig) -> AffinityPrediction {
        predict_affinity(
            &self.history,
            &self.target_issue_id,
            &self.target_features,
            config,
        )
    }
}

/// Map one credit to one feature per normalized role, sorted and deduped.
fn creator_features(credit: &CreatorCredit) -> Vec<AffinityFeature> {
    let mut out: BTreeSet<AffinityFeature> = BTreeSet::new();
    for role in &credit.roles {
        let Some(normalized) = normalize_manual_role(role) else {
            continue;
        };
        out.insert(AffinityFeature::new(
            format!("creator:{normalized}"),
            credit.external_id.to_string(),
            credit.display_name.clone(),
            "creator-credits",
        ));
    }
    out.into_iter().collect()
}

/// All creator and semantic features attributed to one canonical
/// issue, sorted and deduped by feature identity.
fn features_for(
    library: &CreatorLibrary,
    semantic_refs: &HashMap<i64, Vec<SemanticCredit>>,
    issue_id: i64,
) -> Vec<AffinityFeature> {
    let mut out: BTreeSet<AffinityFeature> = BTreeSet::new();
    if let Some(credits) = library.credits.get(&issue_id) {
        for credit in credits {
            out.extend(creator_features(credit));
        }
    }
    if let Some(refs) = semantic_refs.get(&issue_id) {
        out.extend(refs.iter().map(SemanticCredit::to_feature));
    }
    out.into_iter().collect()
}

/// Map the canonical library snapshot to core history rows: rated
/// canonical issues only, latest authoritative rating per issue (the
/// loader's `DISTINCT ON` semantics), rating timestamp in unix seconds
/// (epoch when the loader lost the timestamp), thread id as the series
/// grouping provenance.
fn rated_history(
    library: &CreatorLibrary,
    semantic_refs: &HashMap<i64, Vec<SemanticCredit>>,
) -> Vec<RatedIssue> {
    let mut rows: Vec<(i64, i64, RatedIssue)> = Vec::new();
    for issue in &library.issues {
        let Some(rating) = library.ratings.get(&issue.id) else {
            continue;
        };
        let rated_at = library
            .rating_timestamps
            .get(&issue.id)
            .map(|t| t.timestamp())
            .unwrap_or(0);
        rows.push((
            rated_at,
            issue.id,
            RatedIssue {
                issue_id: issue.id.to_string(),
                rating: *rating,
                rated_at,
                batch_id: None,
                series_id: Some(issue.thread_id.to_string()),
                features: features_for(library, semantic_refs, issue.id),
            },
        ));
    }
    rows.sort_by_key(|(rated_at, issue_id, _)| (*rated_at, *issue_id));
    rows.into_iter().map(|(_, _, row)| row).collect()
}

/// Resolve a requested target to its canonical loaded issue: a
/// suppressed duplicate contributes its canonical twin's features, an
/// unowned or unknown id contributes none.
fn resolve_target(
    library: &CreatorLibrary,
    semantic_refs: &HashMap<i64, Vec<SemanticCredit>>,
    canonical_by_issue: &HashMap<i64, i64>,
    target_issue_id: i64,
) -> (String, Vec<AffinityFeature>, bool) {
    let canonical = canonical_by_issue
        .get(&target_issue_id)
        .copied()
        .unwrap_or(target_issue_id);
    if library.issue(canonical).is_some() {
        (
            canonical.to_string(),
            features_for(library, semantic_refs, canonical),
            true,
        )
    } else {
        (target_issue_id.to_string(), Vec::new(), false)
    }
}

/// Read one reader's rated history and exact target inputs. No writes.
pub async fn load_creator_affinity_input(
    state: &AppState,
    user_id: i32,
    target_issue_id: i64,
) -> Result<CreatorAffinityInput, ApiError> {
    let mut connection = checkout(state).await?;
    // #7023 bullet 6: the loader's set-based statements run as unnamed
    // extended-protocol statements, so PostgreSQL re-JIT-compiles them on
    // every request. At 3,400 ratings the population query's
    // `context->>` expression alone cost ~0.65s of JIT compile per call
    // (12.5ms with jit=off; I33 evidence). These bounded read queries are
    // far too short-lived for JIT to pay off, so disable it for this
    // transaction only: `SET LOCAL` dies with the transaction and can
    // never leak a session setting onto the pooled connection.
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(query_error)?;
    let snapshot = scoped::load_scoped_library(&*transaction, user_id, target_issue_id).await?;
    transaction.commit().await.map_err(query_error)?;
    let history = rated_history(&snapshot.library, &snapshot.semantic_refs);
    let (target_issue_id, target_features, target_owned) = resolve_target(
        &snapshot.library,
        &snapshot.semantic_refs,
        &snapshot.canonical_by_issue,
        target_issue_id,
    );
    Ok(CreatorAffinityInput {
        history,
        target_issue_id,
        target_features,
        tags_by_issue: snapshot.tags_by_issue,
        target_owned,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{CreatorLibrary, OwnedIssue};
    use super::*;
    use crate::affinity::AffinityStatus;
    use chrono::{TimeZone, Utc};
    use std::collections::{HashMap, HashSet};

    fn credit(external_id: i64, roles: &[&str], name: &str) -> CreatorCredit {
        CreatorCredit {
            external_id,
            roles: roles.iter().map(|r| r.to_string()).collect(),
            display_name: name.to_string(),
        }
    }

    fn owned(id: i64, thread_id: i64) -> OwnedIssue {
        OwnedIssue {
            id,
            status: "read".to_string(),
            thread_id,
            thread_title: format!("Series {thread_id}"),
            issue_number: "1".to_string(),
            queue_position: 1,
            position: 1,
        }
    }

    fn library(
        issues: Vec<OwnedIssue>,
        credits: HashMap<i64, Vec<CreatorCredit>>,
        ratings: HashMap<i64, f64>,
        timestamps: HashMap<i64, i64>,
    ) -> CreatorLibrary {
        let issue_index = issues
            .iter()
            .enumerate()
            .map(|(i, issue)| (issue.id, i))
            .collect();
        CreatorLibrary {
            issues,
            issue_index,
            credits,
            ratings,
            rating_timestamps: timestamps
                .into_iter()
                .map(|(id, secs)| (id, Utc.timestamp_opt(secs, 0).unwrap()))
                .collect(),
            metadata_issues: HashSet::new(),
            missing_rating_causes: HashMap::new(),
            coverage_override: None,
        }
    }

    #[test]
    fn creator_features_map_roles_to_namespaces() {
        let features = creator_features(&credit(
            100,
            &["writer", "Cover Artist", "writer", " "],
            "Writer One",
        ));
        let namespaces: Vec<&str> = features.iter().map(|f| f.namespace.as_str()).collect();
        assert_eq!(namespaces, vec!["creator:cover", "creator:writer"]);
        assert!(features.iter().all(|f| f.stable_id == "100"));
        assert!(features.iter().all(|f| f.display_label == "Writer One"));
        assert!(features.iter().all(|f| f.source == "creator-credits"));
    }

    #[test]
    fn rated_history_keeps_rated_only_and_marks_missing_metadata() {
        let lib = library(
            vec![owned(1, 10), owned(2, 10), owned(3, 20)],
            HashMap::from([(1, vec![credit(100, &["writer"], "Writer One")])]),
            HashMap::from([(1, 5.0), (2, 3.0)]),
            HashMap::from([(1, 1_700_000_100), (2, 1_700_000_200)]),
        );
        let history = rated_history(&lib, &HashMap::new());
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].issue_id, "1");
        assert_eq!(history[0].rated_at, 1_700_000_100);
        assert_eq!(history[0].series_id.as_deref(), Some("10"));
        assert_eq!(
            history[0].features,
            vec![AffinityFeature::new(
                "creator:writer",
                "100",
                "Writer One",
                "creator-credits"
            )]
        );
        // Issue 2 is rated but has no credit evidence: still a history
        // row, with no fabricated features.
        assert_eq!(history[1].issue_id, "2");
        assert!(history[1].features.is_empty());
    }

    #[test]
    fn resolve_target_maps_suppressed_duplicate_to_canonical() {
        let lib = library(
            vec![owned(1, 10)],
            HashMap::from([(1, vec![credit(100, &["writer"], "Writer One")])]),
            HashMap::new(),
            HashMap::new(),
        );
        let canonical: HashMap<i64, i64> = HashMap::from([(1, 1), (2, 1)]);
        let (id, features, owned) = resolve_target(&lib, &HashMap::new(), &canonical, 2);
        assert_eq!(id, "1");
        assert!(owned);
        assert_eq!(features.len(), 1);
        assert_eq!(features[0].stable_id, "100");
        let (id, features, owned) = resolve_target(&lib, &HashMap::new(), &canonical, 99);
        assert_eq!(id, "99");
        assert!(!owned);
        assert!(features.is_empty());
    }

    #[tokio::test]
    async fn creator_loading_maps_history_and_target_to_disposable_postgres() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let connection = checkout(&state).await.expect("seed connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9101, 'affinity-a'), (9102, 'affinity-b');
                 INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
                 VALUES (9305, 9101, 'Series A', 0, 1, 'active', 6),
                        (9306, 9101, 'Series A Dup', 0, 2, 'active', 1),
                        (9401, 9102, 'Series B', 0, 1, 'active', 1);
                 INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
                     (9028, 9305, '1', 'read', NOW(), 1),
                     (9029, 9305, '2', 'read', NOW(), 2),
                     (9030, 9305, '3', 'read', NOW(), 3),
                     (9031, 9305, '4', 'read', NOW(), 4),
                     (9032, 9305, '5', 'unread', NOW(), 5),
                     (9033, 9306, '5', 'unread', NOW(), 1),
                     (9402, 9401, '1', 'read', NOW(), 1);
                 INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES
                     (9501, 'comicvine', 'issue', 'cv-9028', '{\"creator_credits\":[{\"id\":100,\"name\":\"Writer One\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW()),
                     (9502, 'comicvine', 'issue', 'cv-9029', '{\"creator_credits\":[{\"id\":100,\"name\":\"Writer One\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW()),
                     (9503, 'comicvine', 'issue', 'cv-9030', '{\"creator_credits\":[{\"id\":100,\"name\":\"Writer One\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW()),
                     (9504, 'comicvine', 'issue', 'cv-target', '{\"creator_credits\":[{\"id\":100,\"name\":\"Writer One\",\"role\":\"writer\"},{\"id\":300,\"name\":\"Cover Artist\",\"role\":\"cover\"}]}'::jsonb, NOW(), NOW()),
                     (9505, 'comicvine', 'issue', 'cv-9402', '{\"creator_credits\":[{\"id\":999,\"name\":\"Other Writer\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW());
                 INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at, evidence_json) VALUES
                     (9028, 9501, 'confirmed', NOW(), NOW(), '{}'::json),
                     (9029, 9502, 'confirmed', NOW(), NOW(), '{}'::json),
                     (9030, 9503, 'confirmed', NOW(), NOW(), '{}'::json),
                     (9032, 9504, 'confirmed', NOW(), NOW(), '{}'::json),
                     (9033, 9504, 'confirmed', NOW(), NOW(), '{}'::json),
                     (9402, 9505, 'confirmed', NOW(), NOW(), '{}'::json);
                 INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) VALUES
                     ('rate', '2023-12-01T00:00:00Z', 9305, 9028, 1, 9101),
                     ('rate', '2024-01-01T00:00:00Z', 9305, 9028, 5, 9101),
                     ('rate', '2024-01-02T00:00:00Z', 9305, 9029, 5, 9101),
                     ('rate', '2024-01-03T00:00:00Z', 9305, 9030, 4, 9101),
                     ('rate', '2024-01-04T00:00:00Z', 9305, 9031, 3, 9101),
                     ('rate', '2024-01-05T00:00:00Z', 9401, 9402, 2, 9102);",
            )
            .await
            .expect("seed affinity fixture");
        drop(connection);

        // Target passed as the suppressed duplicate copy (9033) resolves
        // to the canonical issue (9032) and its credits.
        let input = load_creator_affinity_input(&state, 9101, 9033)
            .await
            .expect("load reader A affinity input");
        assert_eq!(input.target_issue_id, "9032");
        assert!(input.target_owned);
        let target_keys: Vec<(&str, &str)> = input
            .target_features
            .iter()
            .map(|f| (f.namespace.as_str(), f.stable_id.as_str()))
            .collect();
        assert_eq!(
            target_keys,
            vec![("creator:cover", "300"), ("creator:writer", "100")]
        );
        assert_eq!(input.history.len(), 4);
        let first = &input.history[0];
        assert_eq!(first.issue_id, "9028");
        // Latest authoritative rating wins over the earlier 1-star event.
        assert_eq!(first.rating, 5.0);
        assert_eq!(first.series_id.as_deref(), Some("9305"));
        // Issue 9031 is rated with no credit metadata: row stays, features empty.
        let bare = input
            .history
            .iter()
            .find(|r| r.issue_id == "9031")
            .expect("bare rated row");
        assert!(bare.features.is_empty());

        // End to end through the core: mean 4.25 over (5,5,4,3), writer
        // effect (0.75+0.75-0.25)/(3+2)=0.25, cover unknown in history.
        let config = AffinityConfig {
            shrinkage: 2.0,
            ..AffinityConfig::default()
        };
        let prediction = input.predict(config.clone());
        assert_eq!(prediction.status, AffinityStatus::Ready);
        assert!((prediction.estimate.unwrap() - 4.5).abs() < 1e-9);
        assert_eq!(prediction.matching_evidence_issues, 3);
        approx_coverage(&prediction);

        // Reader B's history is B-only (their own writer 999), and A's
        // target issue contributes no features: no cross-reader leak,
        // and the core reports insufficient evidence for B's target.
        let foreign = load_creator_affinity_input(&state, 9102, 9032)
            .await
            .expect("load reader B affinity input");
        assert_eq!(foreign.history.len(), 1);
        assert_eq!(foreign.history[0].issue_id, "9402");
        assert_eq!(foreign.history[0].features[0].stable_id, "999");
        assert!(foreign.target_features.is_empty());
        assert!(!foreign.target_owned);
        assert_eq!(foreign.target_issue_id, "9032");
        let foreign_pred = foreign.predict(config);
        assert_eq!(foreign_pred.status, AffinityStatus::InsufficientEvidence);
        assert_eq!(
            foreign_pred.estimate,
            Some(crate::affinity::DEFAULT_ESTIMATE)
        );
    }

    #[tokio::test]
    async fn affinity_loader_jit_setting_does_not_leak_to_the_pool() {
        // The loader disables JIT with `SET LOCAL` inside its read
        // transaction (#7023 bullet 6). A one-connection pool makes the
        // leak check deterministic: the connection handed back after the
        // load is the same session the loader ran on, so a session-level
        // `SET` (instead of `SET LOCAL`) would show up here. No
        // wall-clock assertion: timing varies by host, the transaction
        // scope of the setting does not.
        let state = crate::test_support::test_state(1)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let connection = checkout(&state).await.expect("seed connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9101, 'affinity-jit');
                 INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
                 VALUES (9305, 9101, 'Series A', 0, 1, 'active', 2);
                 INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
                     (9028, 9305, '1', 'read', NOW(), 1),
                     (9032, 9305, '2', 'unread', NOW(), 2);
                 INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES
                     (9501, 'comicvine', 'issue', 'cv-9028', '{\"creator_credits\":[{\"id\":100,\"name\":\"Writer One\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW());
                 INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at, evidence_json)
                 VALUES (9028, 9501, 'confirmed', NOW(), NOW(), '{}'::json);
                 INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) VALUES
                     ('rate', '2024-01-01T00:00:00Z', 9305, 9028, 5, 9101);",
            )
            .await
            .expect("seed affinity jit fixture");
        let jit_before: String = connection
            .query_one("SELECT current_setting('jit')", &[])
            .await
            .expect("jit setting before load")
            .get(0);
        drop(connection);

        let input = load_creator_affinity_input(&state, 9101, 9032)
            .await
            .expect("load affinity input");
        assert!(input.target_owned);
        assert_eq!(input.history.len(), 1);

        let connection = checkout(&state).await.expect("post-load connection");
        let jit_after: String = connection
            .query_one("SELECT current_setting('jit')", &[])
            .await
            .expect("jit setting after load")
            .get(0);
        assert_eq!(jit_before, jit_after);
    }

    fn approx_coverage(prediction: &AffinityPrediction) {
        // One of two target features (writer) is known from history.
        assert_eq!(prediction.known_feature_count, 1);
        assert!((prediction.coverage - 0.5).abs() < 1e-9);
    }
}
