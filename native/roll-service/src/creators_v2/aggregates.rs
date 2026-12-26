//! Attribution, coverage, rating distribution and per-series aggregates.

use super::*;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Attribution {
    pub(super) issue_ids: BTreeSet<i64>,
    pub(super) roles: BTreeSet<String>,
    pub(super) display_name: String,
}

pub(super) fn attribution(library: &CreatorLibrary, creator_id: i64) -> Option<Attribution> {
    let mut result = Attribution {
        issue_ids: BTreeSet::new(),
        roles: BTreeSet::new(),
        display_name: String::new(),
    };
    let mut found_name = false;
    for issue in &library.issues {
        let Some(credits) = library.credits.get(&issue.id) else {
            continue;
        };
        for credit in credits {
            if credit.external_id == creator_id {
                result.issue_ids.insert(issue.id);
                result.roles.extend(credit.roles.iter().cloned());
                if !found_name {
                    result.display_name = credit.display_name.clone();
                    found_name = true;
                }
            }
        }
    }
    if result.issue_ids.is_empty() || !found_name {
        None
    } else {
        Some(result)
    }
}

pub(super) fn has_headline_role(credit: &CreatorCredit) -> bool {
    credit
        .roles
        .iter()
        .any(|role| HEADLINE_ROLES.contains(&role.as_str()))
}

pub(super) fn roles_on_issue(library: &CreatorLibrary, creator_id: i64, issue_id: i64) -> Vec<String> {
    library
        .credits
        .get(&issue_id)
        .into_iter()
        .flatten()
        .filter(|credit| credit.external_id == creator_id)
        .flat_map(|credit| credit.roles.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(super) fn coverage(library: &CreatorLibrary) -> CreatorSummaryCoverage {
    if let Some(totals) = &library.coverage_override {
        return totals.clone();
    }
    let rated: HashSet<i64> = library.ratings.keys().copied().collect();
    let mut read_unrated = HashSet::new();
    let mut unread = HashSet::new();
    for issue in &library.issues {
        if issue.status == "read" && !library.ratings.contains_key(&issue.id) {
            read_unrated.insert(issue.id);
        } else if issue.status == "unread" {
            unread.insert(issue.id);
        }
    }
    let with_metadata = |ids: &HashSet<i64>| {
        ids.iter()
            .filter(|id| library.metadata_issues.contains(id))
            .count() as i64
    };
    let rated_total = rated.len() as i64;
    let rated_with = with_metadata(&rated);
    let read_total = read_unrated.len() as i64;
    let read_with = with_metadata(&read_unrated);
    let unread_total = unread.len() as i64;
    let unread_with = with_metadata(&unread);
    CreatorSummaryCoverage {
        rated_issues_total: rated_total,
        rated_issues_with_creator_metadata: rated_with,
        ratings_complete: rated_with >= rated_total,
        read_unrated_issues_total: read_total,
        read_unrated_issues_with_creator_metadata: read_with,
        read_unrated_complete: read_with >= read_total,
        unread_issues_total: unread_total,
        unread_issues_with_creator_metadata: unread_with,
        upcoming_complete: unread_with >= unread_total,
    }
}

pub(super) fn rating_distribution(ratings: &[f64]) -> Option<CreatorRatingDistribution> {
    if ratings.is_empty() {
        return None;
    }
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for rating in RATING_BUCKETS {
        counts.insert(format!("{rating:?}"), 0);
    }
    for rating in ratings {
        let bucket = (rating * 2.0).round() / 2.0;
        let bucket = bucket.clamp(0.5, 5.0);
        *counts.entry(format!("{bucket:?}")).or_default() += 1;
    }
    Some(CreatorRatingDistribution {
        buckets: RATING_BUCKETS
            .iter()
            .map(|rating| CreatorRatingBucket {
                rating: *rating,
                count: *counts.get(&format!("{rating:?}")).unwrap_or(&0),
            })
            .collect(),
        sample_count: ratings.len() as i64,
        mean_rating: round2(mean(ratings)),
        median_rating: round2(median(ratings)),
        min_rating: ratings.iter().copied().fold(f64::INFINITY, f64::min),
        max_rating: ratings.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    })
}

// ---------------------------------------------------------------------------
// Series aggregation, issue projection, detail and drilldown
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct SeriesAggregate {
    pub(super) thread_id: i64,
    pub(super) thread_title: String,
    pub(super) attributed_issue_count: i64,
    pub(super) rated_issue_ids: Vec<i64>,
    pub(super) ratings: Vec<f64>,
    pub(super) roles: BTreeSet<String>,
    pub(super) unread_issue_count: i64,
    pub(super) read_unrated_issue_count: i64,
    pub(super) metadata_complete: bool,
}

impl SeriesAggregate {
    pub(super) fn rated_issue_count(&self) -> i64 {
        self.rated_issue_ids.len() as i64
    }

    pub(super) fn average_rating(&self) -> Option<f64> {
        (!self.ratings.is_empty()).then(|| round2(mean(&self.ratings)))
    }

    pub(super) fn lowest_rating(&self) -> Option<f64> {
        self.ratings.iter().copied().fold1(f64::min)
    }

    pub(super) fn highest_rating(&self) -> Option<f64> {
        self.ratings.iter().copied().fold1(f64::max)
    }
}

pub(super) trait FoldFirst {
    fn fold1(self, function: fn(f64, f64) -> f64) -> Option<f64>;
}

impl<T: Iterator<Item = f64>> FoldFirst for T {
    fn fold1(mut self, function: fn(f64, f64) -> f64) -> Option<f64> {
        self.next().map(|first| self.fold(first, function))
    }
}

pub(super) fn series_sort_key(thread_id: i64) -> String {
    format!("thread:{thread_id}")
}

pub(super) fn aggregate_series(
    library: &CreatorLibrary,
    creator_id: i64,
    attribution: &Attribution,
) -> Vec<SeriesAggregate> {
    let mut completeness: HashMap<i64, bool> = HashMap::new();
    for issue in &library.issues {
        let covered = library.metadata_issues.contains(&issue.id);
        completeness
            .entry(issue.thread_id)
            .and_modify(|value| *value = *value && covered)
            .or_insert(covered);
    }

    let mut groups: BTreeMap<i64, SeriesAggregate> = BTreeMap::new();
    for issue_id in attribution.issue_ids.iter().copied() {
        let Some(issue) = library.issue(issue_id) else {
            continue;
        };
        let aggregate = groups
            .entry(issue.thread_id)
            .or_insert_with(|| SeriesAggregate {
                thread_id: issue.thread_id,
                thread_title: issue.thread_title.clone(),
                attributed_issue_count: 0,
                rated_issue_ids: Vec::new(),
                ratings: Vec::new(),
                roles: BTreeSet::new(),
                unread_issue_count: 0,
                read_unrated_issue_count: 0,
                metadata_complete: completeness.get(&issue.thread_id).copied().unwrap_or(true),
            });
        aggregate.attributed_issue_count += 1;
        aggregate
            .roles
            .extend(roles_on_issue(library, creator_id, issue_id));
        if issue.status == "unread" {
            aggregate.unread_issue_count += 1;
        }
        if let Some(rating) = library.ratings.get(&issue_id) {
            aggregate.rated_issue_ids.push(issue_id);
            aggregate.ratings.push(*rating);
        } else if issue.status == "read" {
            aggregate.read_unrated_issue_count += 1;
        }
    }

    let mut aggregates: Vec<SeriesAggregate> = groups
        .into_values()
        .filter(|aggregate| !aggregate.rated_issue_ids.is_empty())
        .collect();
    aggregates.sort_by(|a, b| {
        b.rated_issue_count()
            .cmp(&a.rated_issue_count())
            .then_with(|| {
                a.thread_title
                    .to_lowercase()
                    .cmp(&b.thread_title.to_lowercase())
            })
            .then_with(|| a.thread_title.cmp(&b.thread_title))
            .then_with(|| a.thread_id.cmp(&b.thread_id))
    });
    aggregates
}

pub(super) fn build_series_group(aggregate: &SeriesAggregate) -> CreatorSeriesGroup {
    CreatorSeriesGroup {
        series_key: series_sort_key(aggregate.thread_id),
        thread_id: aggregate.thread_id,
        thread_title: aggregate.thread_title.clone(),
        rated_issue_count: aggregate.rated_issue_count(),
        average_rating: aggregate.average_rating(),
        lowest_rating: aggregate.lowest_rating(),
        highest_rating: aggregate.highest_rating(),
        roles: aggregate.roles.iter().cloned().collect(),
        unread_issue_count: aggregate.unread_issue_count,
        read_unrated_issue_count: aggregate.read_unrated_issue_count,
        metadata_complete: aggregate.metadata_complete,
        sort_key: format!("{:012}", aggregate.thread_id),
        population_scope: CreatorSeriesPopulationScope::AllVerifiedCredits,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum IssueRowOrder {
    Recent,
    Upcoming,
}

pub(super) fn issue_row(
    library: &CreatorLibrary,
    creator_id: i64,
    issue: &OwnedIssue,
    order: IssueRowOrder,
) -> CreatorIssueRow {
    let sort_key = match order {
        IssueRowOrder::Recent => issue.id.to_string(),
        IssueRowOrder::Upcoming => format!(
            "{:07}:{:07}:{}",
            issue.queue_position, issue.position, issue.id
        ),
    };
    CreatorIssueRow {
        issue_id: issue.id,
        issue_number: issue.issue_number.clone(),
        thread_id: issue.thread_id,
        thread_title: issue.thread_title.clone(),
        status: issue.status.clone(),
        roles: roles_on_issue(library, creator_id, issue.id),
        effective_rating: library.ratings.get(&issue.id).copied(),
        rating_timestamp: library.rating_timestamps.get(&issue.id).map(iso_timestamp),
        sort_key,
    }
}

pub(super) fn recent_rows(
    library: &CreatorLibrary,
    creator_id: i64,
    ids: &BTreeSet<i64>,
    page_offset: usize,
    limit: usize,
) -> Vec<CreatorIssueRow> {
    ids.iter()
        .copied()
        .filter_map(|id| library.issue(id))
        .filter(|issue| library.credits.contains_key(&issue.id))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        // Keyset conversion is owned by #7606 (creator aggregate paging).
        .skip(page_offset)
        .take(limit)
        .map(|issue| issue_row(library, creator_id, issue, IssueRowOrder::Recent))
        .collect()
}

pub(super) fn filter_aggregate_to_headline(
    aggregate: &SeriesAggregate,
    rated_issue_ids: &BTreeSet<i64>,
) -> Option<SeriesAggregate> {
    let headline_ids: Vec<i64> = aggregate
        .rated_issue_ids
        .iter()
        .copied()
        .filter(|id| rated_issue_ids.contains(id))
        .collect();
    if headline_ids.len() < MIN_SERIES_SAMPLE {
        return None;
    }
    let id_to_rating: HashMap<i64, f64> = aggregate
        .rated_issue_ids
        .iter()
        .copied()
        .zip(aggregate.ratings.iter().copied())
        .collect();
    let headline_ratings: Vec<f64> = headline_ids
        .iter()
        .filter_map(|id| id_to_rating.get(id).copied())
        .collect();
    Some(SeriesAggregate {
        thread_id: aggregate.thread_id,
        thread_title: aggregate.thread_title.clone(),
        attributed_issue_count: aggregate.attributed_issue_count,
        rated_issue_ids: headline_ids,
        ratings: headline_ratings,
        roles: aggregate.roles.clone(),
        unread_issue_count: aggregate.unread_issue_count,
        read_unrated_issue_count: aggregate.read_unrated_issue_count,
        metadata_complete: aggregate.metadata_complete,
    })
}

pub(super) fn series_insight(aggregate: &SeriesAggregate) -> CreatorSeriesInsight {
    let group = build_series_group(aggregate);
    CreatorSeriesInsight {
        series_key: group.series_key,
        thread_id: group.thread_id,
        thread_title: group.thread_title,
        rated_issue_count: group.rated_issue_count,
        average_rating: aggregate.average_rating().unwrap_or(0.0),
        lowest_rating: aggregate.lowest_rating().unwrap_or(0.0),
        highest_rating: aggregate.highest_rating().unwrap_or(0.0),
        roles: group.roles,
        metadata_complete: group.metadata_complete,
        sort_key: series_sort_key(group.thread_id),
    }
}
