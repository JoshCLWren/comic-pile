//! Scoped population loading for affinity input (#7023 slice 3).
//!
//! The per-request path must not materialize the reader's whole
//! unfiltered library: the core fits on rated history plus one target,
//! so the population is exactly the reader's rated canonical issues,
//! the requested target, and any owned copies sharing the target's
//! confirmed ComicVine identity (so duplicate-callers resolve to the
//! same canonical issue as the full-library election). One set-based
//! population query (bounded by `AFFINITY_POPULATION_LIMIT`, checked
//! before any per-row work), then the same credit/rating query shapes
//! and the same `load_dedupe` + `apply` folding the full library
//! loader uses, filtered to the population with `= ANY($2)`.
//!
//! Complexity is O(population + their credits), independent of the
//! reader's unread/unrated library size.

use super::super::semantic_credits::{self, SemanticCredit};
use super::super::tag_features::{self, AffinityTagsByIssue};
use super::super::{
    creator_credits, creators_v2_identity, extract_manual_credits, load_manual_credit_rows,
    query_error, CreatorCredit, CreatorLibrary, OwnedIssue,
};
use crate::ApiError;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Hard bound on the rated-plus-target population one request may fit.
/// The sentinel row beyond it (see the limit below) turns an oversized
/// history into a typed 422 instead of unbounded allocation/work.
const MAX_AFFINITY_HISTORY_ROWS: usize = 100_000;
/// Population query limit: `MAX_AFFINITY_HISTORY_ROWS + 1` so overflow
/// is detectable from the returned row count alone.
const AFFINITY_POPULATION_LIMIT: i64 = 100_001;

/// Baseline population: all rated canonical issues plus the target and its
/// confirmed-identity siblings. This carries the personal-mean/history rows
/// the model needs; unrelated issues keep their ratings but no metadata.
pub(crate) const POPULATION_SQL: &str = "WITH target_identity AS (
        SELECT MIN(m.external_identity_id::bigint) AS identity_id
        FROM issue_external_identity_mappings m
        JOIN external_identities e ON e.id = m.external_identity_id
        WHERE m.issue_id::bigint = $2::bigint AND m.status = 'confirmed'
              AND e.provider = 'comicvine' AND e.entity_type = 'issue')
    SELECT i.id::bigint, i.status, i.thread_id::bigint, i.issue_number, t.title,
           t.queue_position::bigint, i.position::bigint
    FROM issues i JOIN threads t ON t.id = i.thread_id
    WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
          AND (i.id::bigint = $2::bigint
               OR EXISTS (SELECT 1 FROM events ev
                          WHERE ev.issue_id = i.id AND ev.type = 'rate'
                                AND ev.rating IS NOT NULL
                                AND ev.undone_by_snapshot_id IS NULL)
               OR EXISTS (SELECT 1 FROM issue_external_identity_mappings m
                          JOIN target_identity ti
                            ON ti.identity_id IS NOT NULL
                               AND m.external_identity_id::bigint = ti.identity_id
                          WHERE m.issue_id = i.id AND m.status = 'confirmed'))
    ORDER BY i.id::bigint
    LIMIT $3";

/// Issues that share a typed ComicVine character/team/creator/story arc with
/// the target's confirmed identity. Only these (plus target/siblings) need
/// feature metadata; unrelated rated issues contribute baseline evidence.
pub(crate) const RELATED_POPULATION_SQL: &str = "WITH target_identity AS (
        SELECT MIN(m.external_identity_id::bigint) AS identity_id
        FROM issue_external_identity_mappings m
        JOIN external_identities e ON e.id = m.external_identity_id
        WHERE m.issue_id::bigint = $2::bigint AND m.status = 'confirmed'
              AND e.provider = 'comicvine' AND e.entity_type = 'issue'),
    target_entities AS (
        SELECT ce.kind, ce.comicvine_id
        FROM target_identity ti
        JOIN comicvine_issue_entities ce
          ON ce.issue_external_identity_id = ti.identity_id
        WHERE ti.identity_id IS NOT NULL)
    SELECT DISTINCT issue_id FROM (
        SELECT i.id::bigint AS issue_id
        FROM target_entities te
        JOIN comicvine_issue_entities ce
          ON ce.kind = te.kind AND ce.comicvine_id = te.comicvine_id
        JOIN issue_external_identity_mappings m
          ON m.external_identity_id = ce.issue_external_identity_id
         AND m.status = 'confirmed'
        JOIN issues i ON i.id = m.issue_id
        JOIN threads t ON t.id = i.thread_id
        WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
        UNION
        SELECT i.id::bigint AS issue_id
        FROM target_identity ti
        JOIN issue_external_identity_mappings m
          ON m.external_identity_id::bigint = ti.identity_id
         AND m.status = 'confirmed'
        JOIN issues i ON i.id = m.issue_id
        JOIN threads t ON t.id = i.thread_id
        WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
          AND ti.identity_id IS NOT NULL
    ) related
    ORDER BY issue_id";

pub(super) struct ScopedAffinity {
    pub library: CreatorLibrary,
    pub canonical_by_issue: HashMap<i64, i64>,
    pub semantic_refs: HashMap<i64, Vec<SemanticCredit>>,
    pub tags_by_issue: AffinityTagsByIssue,
}

/// Load the owner-scoped rated/target population and fold its metadata onto
/// the canonical issues elected by the existing identity dedupe.
pub(super) async fn load_scoped_library<C>(
    connection: &C,
    user_id: i32,
    target_issue_id: i64,
) -> Result<ScopedAffinity, ApiError>
where
    C: tokio_postgres::GenericClient + Sync,
{
    let issue_rows = connection
        .query(
            POPULATION_SQL,
            &[&user_id, &target_issue_id, &AFFINITY_POPULATION_LIMIT],
        )
        .await
        .map_err(query_error)?;
    if issue_rows.len() > MAX_AFFINITY_HISTORY_ROWS {
        return Err(ApiError::with_status(
            StatusCode::UNPROCESSABLE_ENTITY,
            "affinity history exceeds supported bounds".to_string(),
        ));
    }
    let mut issues: Vec<OwnedIssue> = issue_rows
        .iter()
        .map(|row| OwnedIssue {
            id: row.get(0),
            status: row.get(1),
            thread_id: row.get(2),
            issue_number: row.get(3),
            thread_title: row.get(4),
            queue_position: row.get(5),
            position: row.get(6),
        })
        .collect();
    issues.sort_by_key(|issue| issue.id);
    let mut issue_index: HashMap<i64, usize> = issues
        .iter()
        .enumerate()
        .map(|(index, issue)| (issue.id, index))
        .collect();
    let population: Vec<i64> = issues.iter().map(|issue| issue.id).collect();
    let issue_filter: Option<Vec<i64>> = Some(population.clone());

    let thread_ids: Vec<i64> = issues
        .iter()
        .map(|issue| issue.thread_id)
        .collect::<BTreeSet<i64>>()
        .into_iter()
        .collect();
    let thread_manual = if thread_ids.is_empty() {
        HashMap::new()
    } else {
        load_manual_credit_rows(connection, user_id, Some(&thread_ids)).await?
    };

    // Baseline evidence (all rated rows) stays in history for personal mean
    // and model fitting; only issues sharing a typed entity with the target
    // need creator/semantic/tag metadata.
    let related_rows = connection
        .query(RELATED_POPULATION_SQL, &[&user_id, &target_issue_id])
        .await
        .map_err(query_error)?;
    let mut related_set: HashSet<i64> = related_rows.iter().map(|row| row.get(0)).collect();
    related_set.insert(target_issue_id);
    let metadata_population: Vec<i64> = if related_rows.is_empty() {
        population.clone()
    } else {
        population
            .iter()
            .copied()
            .filter(|id| related_set.contains(id))
            .collect()
    };
    let metadata_filter: Option<Vec<i64>> = Some(metadata_population.clone());

    let mut credits: HashMap<i64, Vec<CreatorCredit>> = HashMap::new();
    let mut semantic: HashMap<i64, Vec<SemanticCredit>> = HashMap::new();
    let mut metadata_issues: HashSet<i64> = HashSet::new();
    for row in connection
        .query(
            creator_credits::READER_CREDITS,
            &[&user_id, &metadata_filter, &true],
        )
        .await
        .map_err(query_error)?
    {
        let issue_id: i64 = row.get(0);
        if row.get::<_, &str>(1) == "person" {
            let credit = creator_credits::person(&row);
            if !credit.roles.is_empty() {
                metadata_issues.insert(issue_id);
                credits.entry(issue_id).or_default().push(credit);
            }
        } else if let Some(credit) = semantic_credits::from_row(&row) {
            semantic.entry(issue_id).or_default().push(credit);
        }
    }
    for issue in &issues {
        if credits.contains_key(&issue.id) {
            continue;
        }
        if let Some(rows) = thread_manual.get(&issue.thread_id) {
            let found = extract_manual_credits(rows);
            if !found.is_empty() {
                metadata_issues.insert(issue.id);
                credits.insert(issue.id, found);
            }
        }
    }
    for values in credits.values_mut() {
        values.sort_by(|a, b| {
            a.external_id
                .cmp(&b.external_id)
                .then(a.roles.cmp(&b.roles))
        });
        values.dedup_by(|a, b| a.external_id == b.external_id && a.roles == b.roles);
    }

    let mut ratings: HashMap<i64, f64> = HashMap::new();
    let mut rating_timestamps: HashMap<i64, DateTime<Utc>> = HashMap::new();
    for row in connection
        .query(
            "SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint, ev.rating, ev.timestamp
             FROM events ev
             JOIN issues i ON i.id = ev.issue_id
             JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND ev.type = 'rate' AND ev.issue_id IS NOT NULL
                   AND i.merged_into_issue_id IS NULL
                   AND ev.rating IS NOT NULL
                   AND ev.undone_by_snapshot_id IS NULL
                   AND ($2::bigint[] IS NULL OR ev.issue_id = ANY($2::bigint[]))
             ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC",
            &[&user_id, &issue_filter],
        )
        .await
        .map_err(query_error)?
    {
        let issue_id: i64 = row.get(0);
        let rating: f64 = row
            .try_get::<_, f64>(1)
            .or_else(|_| row.try_get::<_, f32>(1).map(f64::from))
            .map_err(query_error)?;
        ratings.insert(issue_id, rating);
        if let Ok(timestamp) = row.try_get::<_, DateTime<Utc>>(2) {
            rating_timestamps.insert(issue_id, timestamp);
        }
    }

    let dedupe = creators_v2_identity::load_dedupe(connection, user_id, Some(&population)).await?;
    let canonical_by_issue = dedupe.canonical_by_issue.clone();
    creators_v2_identity::apply(
        &dedupe,
        &mut issues,
        &mut issue_index,
        &mut credits,
        &mut ratings,
        &mut rating_timestamps,
        &mut metadata_issues,
    );

    // Fold semantic credits onto canonical issues exactly as `apply`
    // folds creator credits: a suppressed copy's entities join its
    // canonical twin, and one stable id per kind votes once per issue.
    let mut folded_semantic: HashMap<i64, Vec<SemanticCredit>> = HashMap::new();
    for (issue_id, refs) in semantic {
        let canonical = canonical_by_issue
            .get(&issue_id)
            .copied()
            .unwrap_or(issue_id);
        folded_semantic.entry(canonical).or_default().extend(refs);
    }
    for refs in folded_semantic.values_mut() {
        refs.sort_by(|a, b| {
            (a.kind, a.external_id, a.source, &a.display_name).cmp(&(
                b.kind,
                b.external_id,
                b.source,
                &b.display_name,
            ))
        });
        refs.dedup_by(|discarded, kept| {
            if discarded.kind != kept.kind || discarded.external_id != kept.external_id {
                return false;
            }
            if discarded.display_name != kept.display_name {
                kept.aliases
                    .insert(std::mem::take(&mut discarded.display_name));
            }
            kept.aliases.append(&mut discarded.aliases);
            kept.aliases.remove(&kept.display_name);
            true
        });
    }

    let tags =
        tag_features::load_effective_tags(connection, user_id, &population, &canonical_by_issue)
            .await?;
    Ok(ScopedAffinity {
        library: CreatorLibrary {
            issues,
            issue_index,
            credits,
            ratings,
            rating_timestamps,
            metadata_issues,
            missing_rating_causes: HashMap::new(),
            coverage_override: None,
        },
        canonical_by_issue,
        semantic_refs: folded_semantic,
        tags_by_issue: tags,
    })
}
