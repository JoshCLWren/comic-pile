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
    affinity::{
        affinity_backtest_retrospective, predict_affinity,
        predict_affinity_retrospective, AffinityConfig, AffinityFeature, AffinityPrediction,
        BacktestReport, RatedIssue,
    },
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
    /// all distinct inheritance sources. Tags are classified and merged
    /// into history/target features by `affinity_identity` (#7170); this
    /// map stays as the provenance record.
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

    /// Retrospective variant of `predict`: tag-derived features whose
    /// tag was assigned after a row's rating timestamp stay visible,
    /// so a later tag assignment leaks into that rating's fold. The
    /// result is the separately labelled retrospective analysis.
    pub fn predict_retrospective(&self, config: AffinityConfig) -> AffinityPrediction {
        predict_affinity_retrospective(
            &self.history,
            &self.target_issue_id,
            &self.target_features,
            config,
        )
    }

    /// Retrospective backtest over this loaded history; the report is
    /// labelled `retrospective`.
    pub fn backtest_retrospective(&self, config: AffinityConfig) -> BacktestReport {
        affinity_backtest_retrospective(&self.history, config)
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

/// Provider (creator/semantic credit) features attributed to one
/// canonical issue, sorted and deduped by feature identity.
fn provider_features_for(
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

/// Names observed beside the same provider ID are identity evidence, not
/// votes. Yields one feature per alternate label so the tag proof index
/// can match a tag name to any observed label for the exact ID and kind.
fn semantic_alias_evidence(
    semantic_refs: &HashMap<i64, Vec<SemanticCredit>>,
    issue_id: i64,
) -> impl Iterator<Item = AffinityFeature> + '_ {
    semantic_refs
        .get(&issue_id)
        .into_iter()
        .flatten()
        .flat_map(|credit| {
            credit.aliases.iter().map(move |alias| {
                AffinityFeature::new(
                    credit.kind.namespace(),
                    credit.external_id.to_string(),
                    alias.clone(),
                    credit.source,
                )
            })
        })
}

/// All features attributed to one canonical issue: provider features
/// merged with the issue's tag features under the #7170 category policy
/// and proven-identity dedupe (see `affinity_identity`).
fn features_for(
    library: &CreatorLibrary,
    semantic_refs: &HashMap<i64, Vec<SemanticCredit>>,
    issue_id: i64,
    tags: &[AffinityTag],
    index: &super::affinity_identity::ProviderIdentityIndex,
) -> Vec<AffinityFeature> {
    let provider = provider_features_for(library, semantic_refs, issue_id);
    // When both tags and alternate labels exist, the tag resolver must see
    // the canonical label and every observed alternate as identity
    // evidence for the same provider id, so a tag naming an alias merges
    // once instead of voting alongside the canonical feature.
    let mut aliases = semantic_alias_evidence(semantic_refs, issue_id).peekable();
    let evidence: Vec<_> = if !tags.is_empty() && aliases.peek().is_some() {
        provider.iter().cloned().chain(aliases).collect()
    } else {
        Vec::new()
    };
    let identity_evidence = if evidence.is_empty() {
        &provider
    } else {
        &evidence
    };
    let tag_features = super::affinity_identity::tag_features_for_issue(
        tags,
        identity_evidence,
        index,
        normalize_manual_role,
    );
    super::affinity_identity::merge_tag_features(provider, tag_features)
}

/// Map the canonical library snapshot to core history rows: rated
/// canonical issues only, latest authoritative rating per issue (the
/// loader's `DISTINCT ON` semantics), rating timestamp in unix seconds
/// (epoch when the loader lost the timestamp), thread id as the series
/// grouping provenance.
fn rated_history(
    library: &CreatorLibrary,
    semantic_refs: &HashMap<i64, Vec<SemanticCredit>>,
    tags_by_issue: &HashMap<i64, Vec<AffinityTag>>,
    index: &super::affinity_identity::ProviderIdentityIndex,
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
                features: features_for(
                    library,
                    semantic_refs,
                    issue.id,
                    tags_by_issue.get(&issue.id).map_or(&[], Vec::as_slice),
                    index,
                ),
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
    tags_by_issue: &HashMap<i64, Vec<AffinityTag>>,
    index: &super::affinity_identity::ProviderIdentityIndex,
    target_issue_id: i64,
) -> (String, Vec<AffinityFeature>, bool) {
    let canonical = canonical_by_issue
        .get(&target_issue_id)
        .copied()
        .unwrap_or(target_issue_id);
    if library.issue(canonical).is_some() {
        (
            canonical.to_string(),
            features_for(
                library,
                semantic_refs,
                canonical,
                tags_by_issue.get(&canonical).map_or(&[], Vec::as_slice),
                index,
            ),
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
    // Population-wide provider index for proven tag->provider resolution
    // (#7170): every provider feature in the loaded scoped population.
    let provider_index = super::affinity_identity::ProviderIdentityIndex::build(
        snapshot
            .library
            .issues
            .iter()
            .flat_map(|issue| {
                provider_features_for(&snapshot.library, &snapshot.semantic_refs, issue.id)
                    .into_iter()
                    .chain(semantic_alias_evidence(&snapshot.semantic_refs, issue.id))
            })
            .collect::<Vec<_>>()
            .iter(),
    );
    let history = rated_history(
        &snapshot.library,
        &snapshot.semantic_refs,
        &snapshot.tags_by_issue,
        &provider_index,
    );
    let (target_issue_id, target_features, target_owned) = resolve_target(
        &snapshot.library,
        &snapshot.semantic_refs,
        &snapshot.canonical_by_issue,
        &snapshot.tags_by_issue,
        &provider_index,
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
mod tests;
