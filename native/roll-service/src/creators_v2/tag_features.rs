//! Load effective tags on the same owner-scoped population as affinity credits.
//! Tag classification and scoring are separate; no tag here becomes a feature.

use super::query_error;
use crate::{tags::effective_sources::EFFECTIVE_TAG_SOURCES_CTE, ApiError};
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AffinityTagSource {
    pub target_type: String,
    pub target_id: i32,
    pub assigned_at: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AffinityTag {
    pub id: i32,
    pub normalized_name: String,
    pub scope: String,
    pub sources: BTreeSet<AffinityTagSource>,
}

pub(super) type AffinityTagsByIssue = HashMap<i64, Vec<AffinityTag>>;

static TAGS_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "WITH owned AS (
           SELECT i.id, i.thread_id FROM issues i
           JOIN threads t ON t.id=i.thread_id AND t.user_id=$1
           WHERE i.id=ANY($2::bigint[]) AND i.merged_into_issue_id IS NULL
         ),
         {EFFECTIVE_TAG_SOURCES_CTE}
         SELECT issue_id::bigint,tag_id,normalized_name,scope,target_type,target_id,created_at
         FROM effective_tag_sources"
    )
});

pub(super) async fn load_effective_tags<C: tokio_postgres::GenericClient + Sync>(
    connection: &C,
    user_id: i32,
    population: &[i64],
    canonical_by_issue: &HashMap<i64, i64>,
) -> Result<AffinityTagsByIssue, ApiError> {
    if population.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = connection
        .query(TAGS_SQL.as_str(), &[&user_id, &population])
        .await
        .map_err(query_error)?;
    let mut by_issue: HashMap<i64, BTreeMap<i32, AffinityTag>> = HashMap::new();
    for row in rows {
        let issue_id: i64 = row.try_get(0).map_err(query_error)?;
        let canonical = canonical_by_issue
            .get(&issue_id)
            .copied()
            .unwrap_or(issue_id);
        let id: i32 = row.try_get(1).map_err(query_error)?;
        let source = AffinityTagSource {
            target_type: row.try_get(4).map_err(query_error)?,
            target_id: row.try_get(5).map_err(query_error)?,
            assigned_at: row.try_get(6).map_err(query_error)?,
        };
        let tags = by_issue.entry(canonical).or_default();
        if let Some(tag) = tags.get_mut(&id) {
            tag.sources.insert(source);
        } else {
            tags.insert(
                id,
                AffinityTag {
                    id,
                    normalized_name: row.try_get(2).map_err(query_error)?,
                    scope: row.try_get(3).map_err(query_error)?,
                    sources: BTreeSet::from([source]),
                },
            );
        }
    }
    Ok(by_issue
        .into_iter()
        .map(|(issue_id, tags)| (issue_id, tags.into_values().collect()))
        .collect())
}

impl AffinityTag {
    /// Earliest assignment time across the tag's sources (unix
    /// seconds). The as-of run compares this against a row's rating
    /// timestamp.
    pub fn assigned_at(&self) -> Option<i64> {
        self.sources
            .iter()
            .filter_map(|source| source.assigned_at.timestamp())
            .min()
    }
}
