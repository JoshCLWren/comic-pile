//! Scoped population loading for affinity input (#7023 slice 3, #8357).
//!
//! The per-request path must not materialize the reader's whole
//! unfiltered library: the core fits on rated history plus one target,
//! so the population is exactly the reader's rated canonical issues,
//! the requested target, and any owned copies sharing the target's
//! confirmed ComicVine identity (so duplicate-callers resolve to the
//! same canonical issue as the full-library election). One set-based
//! population query (bounded by `AFFINITY_POPULATION_LIMIT`, checked
//! before any per-row work) returns only the columns the core consumes
//! — issue id, thread id, a read-status code, and the latest
//! authoritative rating with its timestamp folded in set-wise by
//! `DISTINCT ON` — then the same `load_dedupe` + `apply` folding the
//! full library loader uses.
//!
//! Feature metadata (provider/semantic credits, manual credits and
//! effective tags) is loaded set-wise only for issues that can share
//! a feature identity with the target: issues sharing a typed
//! ComicVine entity with it, issues carrying an effective tag whose
//! normalized name the target group also carries, and issues on a
//! thread whose manual credits name someone the target group names
//! (#8357). Unrelated rated rows stay in history as the baseline the
//! personal mean and backtest folds need, but their metadata is never
//! transferred. When the target has no typed relation at all the
//! provider-credit load keeps the #7503 fallback of reading credits
//! for the whole rated population, so the creator-versus-tag family
//! comparison in the backtest still sees honest provider evidence.
//!
//! Complexity is O(population + relevant metadata), independent of
//! the reader's unread/unrated library size.

use super::super::semantic_credits::{self, SemanticCredit};
use super::super::tag_features::{self, AffinityTagsByIssue};
use super::super::{
    creator_credits, creators_v2_identity, extract_manual_credits, load_manual_credit_rows,
    query_error, CreatorCredit, CreatorLibrary, OwnedIssue,
};
use crate::{tags::effective_sources::EFFECTIVE_TAG_SOURCES_CTE, ApiError};
use axum::http::StatusCode;
use chrono::{DateTime, TimeZone, Utc};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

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
              AND e.provider = 'comicvine' AND e.entity_type = 'issue'),
    latest_rating AS (
        SELECT DISTINCT ON (ev.issue_id)
               ev.issue_id, ev.rating,
               floor(extract(epoch from ev.\"timestamp\"))::bigint AS rated_at,
               i.thread_id, i.status
        FROM events ev
        JOIN issues i ON i.id = ev.issue_id
        JOIN threads t ON t.id = i.thread_id
        WHERE t.user_id = $1 AND ev.user_id = $1
              AND ev.type = 'rate' AND ev.issue_id IS NOT NULL
              AND i.merged_into_issue_id IS NULL
              AND ev.rating IS NOT NULL
              AND ev.undone_by_snapshot_id IS NULL
        ORDER BY ev.issue_id, ev.\"timestamp\" DESC, ev.id DESC),
    candidates AS (
        SELECT i.id, i.thread_id, i.status
        FROM issues i JOIN threads t ON t.id = i.thread_id
        WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
              AND i.id::bigint = $2::bigint
        UNION
        SELECT i.id, i.thread_id, i.status
        FROM target_identity ti
        JOIN issue_external_identity_mappings m
          ON m.external_identity_id::bigint = ti.identity_id
         AND m.status = 'confirmed'
        JOIN issues i ON i.id = m.issue_id
        JOIN threads t ON t.id = i.thread_id
        WHERE ti.identity_id IS NOT NULL AND t.user_id = $1
              AND i.merged_into_issue_id IS NULL
        UNION
        SELECT lr.issue_id, lr.thread_id, lr.status
        FROM latest_rating lr)
    SELECT c.id::bigint, c.thread_id::bigint,
           (CASE WHEN btrim(lower(c.status)) = 'read' THEN 1
                 WHEN btrim(lower(c.status)) = 'unread' THEN 2
                 ELSE 0 END)::smallint,
           lr.rating, lr.rated_at
    FROM candidates c
    LEFT JOIN latest_rating lr ON lr.issue_id = c.id
    ORDER BY c.id::bigint
    LIMIT $3";

/// Rated-population issues carrying an effective tag that can classify
/// to a name the target group carries — as a classified tag name or as
/// a provider display label (aliases included). Matching stays a
/// superset: prefix variants (`storyarc:`/`story_arc:`, role aliases)
/// and namespace false positives only load extra rows, while a missed
/// row would silently change that feature's effect. Tag classification
/// itself still happens in Rust; this only narrows the population
/// whose tags are transferred.
pub(crate) static TAG_RELATED_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "WITH owned AS (
           SELECT i.id, i.thread_id FROM issues i
           JOIN threads t ON t.id=i.thread_id AND t.user_id=$1
           WHERE i.id=ANY($2::bigint[]) AND i.merged_into_issue_id IS NULL
         ),
         {EFFECTIVE_TAG_SOURCES_CTE}
         SELECT DISTINCT issue_id::bigint FROM effective_tag_sources
         WHERE EXISTS (SELECT 1 FROM unnest($3::text[]) AS wanted(name)
                       WHERE normalized_name = wanted.name
                          OR normalized_name LIKE '%:' || wanted.name)"
    )
});

/// Population issues on threads whose manual credits name someone the
/// target group names. Names are compared whitespace-normalized the
/// way `extract_manual_credits` normalizes them in Rust; the manual
/// creator ids themselves are still derived there.
pub(crate) const MANUAL_RELATED_SQL: &str = "SELECT DISTINCT i.id::bigint
    FROM issues i JOIN threads t ON t.id = i.thread_id
    JOIN thread_manual_credits mc ON mc.thread_id = t.id
    WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
          AND i.id::bigint = ANY($2::bigint[])
          AND regexp_replace(
                regexp_replace(mc.name, '^[[:space:]]+|[[:space:]]+$', '', 'g'),
                '[[:space:]]+', ' ', 'g') = ANY($3::text[])";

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
        JOIN comicvine_issue_entities ce ON ce.issue_external_identity_id = ti.identity_id
        WHERE ti.identity_id IS NOT NULL)
    SELECT DISTINCT issue_id FROM (
        SELECT i.id::bigint AS issue_id
        FROM issues i
        JOIN threads t ON t.id = i.thread_id
        JOIN issue_external_identity_mappings m ON m.issue_id = i.id AND m.status = 'confirmed'
        JOIN comicvine_issue_entities ce ON ce.issue_external_identity_id = m.external_identity_id
        JOIN target_entities te ON te.kind = ce.kind AND te.comicvine_id = ce.comicvine_id
        WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
          AND i.id = ANY($3::bigint[])
        UNION
        SELECT i.id::bigint AS issue_id
        FROM target_identity ti
        JOIN issue_external_identity_mappings m
          ON m.external_identity_id::bigint = ti.identity_id AND m.status = 'confirmed'
        JOIN issues i ON i.id = m.issue_id
        JOIN threads t ON t.id = i.thread_id
        WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
          AND ti.identity_id IS NOT NULL AND i.id = ANY($3::bigint[])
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
    let mut issues: Vec<OwnedIssue> = Vec::with_capacity(issue_rows.len());
    let mut ratings: HashMap<i64, f64> = HashMap::new();
    let mut rating_timestamps: HashMap<i64, DateTime<Utc>> = HashMap::new();
    for row in &issue_rows {
        let id: i64 = row.get(0);
        issues.push(OwnedIssue {
            id,
            status: match row.get::<_, i16>(2) {
                1 => "read".to_string(),
                2 => "unread".to_string(),
                _ => "unknown".to_string(),
            },
            thread_id: row.get(1),
            issue_number: String::new(),
            thread_title: String::new(),
            queue_position: 0,
            position: 0,
        });
        if let Ok(rating) = row
            .try_get::<_, f64>(3)
            .or_else(|_| row.try_get::<_, f32>(3).map(f64::from))
        {
            ratings.insert(id, rating);
        }
        if let Ok(epoch) = row.try_get::<_, i64>(4) {
            if let Some(timestamp) = Utc.timestamp_opt(epoch, 0).single() {
                rating_timestamps.insert(id, timestamp);
            }
        }
    }
    issues.sort_by_key(|issue| issue.id);
    let mut issue_index: HashMap<i64, usize> = issues
        .iter()
        .enumerate()
        .map(|(index, issue)| (issue.id, index))
        .collect();
    let population: Vec<i64> = issues.iter().map(|issue| issue.id).collect();

    // Elect canonical copies first (the fold itself still runs below,
    // after credits are loaded): the target's canonical group defines
    // whose tags and manual names count as the target's own evidence.
    let dedupe = creators_v2_identity::load_dedupe(connection, user_id, Some(&population)).await?;
    let canonical_by_issue = dedupe.canonical_by_issue.clone();
    let target_canonical = canonical_by_issue
        .get(&target_issue_id)
        .copied()
        .unwrap_or(target_issue_id);
    let target_group: Vec<i64> = population
        .iter()
        .copied()
        .filter(|id| canonical_by_issue.get(id).copied().unwrap_or(*id) == target_canonical)
        .collect();

    // Baseline evidence (all rated rows) stays in history for personal
    // mean and model fitting; feature metadata is transferred only for
    // issues relevant to the target through a typed entity, a shared
    // effective-tag name, or a shared manual-credit name (#8357).
    let related_rows = connection
        .query(
            RELATED_POPULATION_SQL,
            &[&user_id, &target_issue_id, &population],
        )
        .await
        .map_err(query_error)?;
    let typed_related: HashSet<i64> = related_rows.iter().map(|row| row.get(0)).collect();
    let mut relevant: HashSet<i64> = typed_related.clone();
    relevant.extend(target_group.iter().copied());
    relevant.insert(target_issue_id);

    let mut group_ids = target_group.clone();
    if !group_ids.contains(&target_issue_id) {
        group_ids.push(target_issue_id);
    }
    if !group_ids.is_empty() {
        let group_tags = tag_features::load_effective_tags(
            connection,
            user_id,
            &group_ids,
            &canonical_by_issue,
        )
        .await?;
        let mut name_set: BTreeSet<String> = group_tags
            .values()
            .flat_map(|tags| tags.iter())
            .flat_map(|tag| {
                let suffix = tag.normalized_name.rsplit(':').next().unwrap_or_default();
                [tag.normalized_name.clone(), suffix.to_string()]
            })
            .collect();
        // Provider display labels (every observed name for the group's
        // credits, aliases included) are tag-match evidence too: a tag
        // naming the canonical label still joins these rows even when
        // the group's own tag used an alternate label.
        let group_filter: Option<Vec<i64>> = Some(group_ids.clone());
        for row in connection
            .query(creator_credits::READER_CREDITS, &[&user_id, &group_filter, &true])
            .await
            .map_err(query_error)?
        {
            let label: String = row.get(3);
            let normalized = label
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            if !normalized.is_empty() {
                name_set.insert(normalized);
            }
        }
        let names: Vec<String> = name_set.into_iter().collect();
        if !names.is_empty() && !population.is_empty() {
            for row in connection
                .query(TAG_RELATED_SQL.as_str(), &[&user_id, &population, &names])
                .await
                .map_err(query_error)?
            {
                relevant.insert(row.get(0));
            }
        }
    }
    let group_thread_ids: Vec<i64> = group_ids
        .iter()
        .filter_map(|id| issue_index.get(id).map(|index| issues[*index].thread_id))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if !group_thread_ids.is_empty() {
        let group_manual =
            load_manual_credit_rows(connection, user_id, Some(&group_thread_ids)).await?;
        let names: Vec<String> = group_manual
            .values()
            .flat_map(|rows| {
                rows.iter()
                    .map(|(name, _)| name.split_whitespace().collect::<Vec<_>>().join(" "))
            })
            .filter(|name| !name.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !names.is_empty() && !population.is_empty() {
            for row in connection
                .query(MANUAL_RELATED_SQL, &[&user_id, &population, &names])
                .await
                .map_err(query_error)?
            {
                relevant.insert(row.get(0));
            }
        }
    }

    let metadata_population: Vec<i64> = population
        .iter()
        .copied()
        .filter(|id| relevant.contains(id))
        .collect();
    let metadata_set: HashSet<i64> = metadata_population.iter().copied().collect();
    // Provider/semantic credits keep the #8250 population exactly:
    // typed-related issues (plus the target), or the whole rated
    // population as the #7503 fallback when the target has no typed
    // relation at all, so the backtest's creator family still sees
    // its honest history evidence. Tag/manual relevance above only
    // widens which rows transfer those channels.
    let credits_population: Vec<i64> = if typed_related.is_empty() {
        population.clone()
    } else {
        population
            .iter()
            .copied()
            .filter(|id| *id == target_issue_id || typed_related.contains(id))
            .collect()
    };
    let metadata_filter: Option<Vec<i64>> = Some(credits_population);

    let metadata_thread_ids: Vec<i64> = issues
        .iter()
        .filter(|issue| metadata_set.contains(&issue.id))
        .map(|issue| issue.thread_id)
        .collect::<BTreeSet<i64>>()
        .into_iter()
        .collect();
    let thread_manual = if metadata_thread_ids.is_empty() {
        HashMap::new()
    } else {
        load_manual_credit_rows(connection, user_id, Some(&metadata_thread_ids)).await?
    };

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
        if !metadata_set.contains(&issue.id) || credits.contains_key(&issue.id) {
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

    let tags = tag_features::load_effective_tags(
        connection,
        user_id,
        &metadata_population,
        &canonical_by_issue,
    )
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
