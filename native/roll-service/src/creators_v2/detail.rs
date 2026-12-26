//! Creator insights, detail and series issue views.

use super::page_cursor::{encode_issue_cursor, DetailCursor, SeriesCursor, UpcomingCursor};
use super::*;

/// Legacy deployed clients still send offsets. New clients explicitly send a
/// cursor (empty on their first page), so both can work during one release.
pub(super) enum DetailPage {
    Legacy(usize),
    Seek(Option<DetailCursor>),
}

pub(super) enum IssuePage {
    Legacy(usize),
    Seek(Option<i64>),
}

fn series_key(aggregate: &SeriesAggregate) -> SeriesCursor {
    SeriesCursor {
        rated_issue_count: aggregate.rated_issue_count(),
        lower_title: aggregate.thread_title.to_lowercase(),
        title: aggregate.thread_title.clone(),
        thread_id: aggregate.thread_id,
    }
}

fn series_before(left: &SeriesCursor, right: &SeriesCursor) -> bool {
    right
        .rated_issue_count
        .cmp(&left.rated_issue_count)
        .then(left.lower_title.cmp(&right.lower_title))
        .then(left.title.cmp(&right.title))
        .then(left.thread_id.cmp(&right.thread_id))
        != Ordering::Greater
}

fn upcoming_key(issue: &OwnedIssue) -> (i64, i64, i64) {
    (issue.queue_position, issue.position, issue.id)
}

fn page_slice<T>(rows: &[T], start: usize, limit: usize) -> (&[T], bool) {
    let tail = rows.get(start..).unwrap_or_default();
    (&tail[..tail.len().min(limit)], tail.len() > limit)
}

/// Use the sorted identifier set directly, rather than building and skipping
/// the old complete vector. A missing continuation after page one is exhausted.
fn issue_page(
    library: &CreatorLibrary,
    creator_id: i64,
    ids: &BTreeSet<i64>,
    page: &IssuePage,
    limit: usize,
) -> (Vec<CreatorIssueRow>, Option<i64>) {
    let mut ids: Box<dyn Iterator<Item = &i64> + '_> = match page {
        // not-pagination: legacy offset only for clients older than keyset paging (#8058); remove with that rollout
        IssuePage::Legacy(offset) => Box::new(ids.iter().rev().skip(*offset)),
        IssuePage::Seek(None) => Box::new(ids.iter().rev()),
        IssuePage::Seek(Some(last)) => Box::new(ids.range(..*last).rev()),
    };
    let mut rows: Vec<_> = ids
        .by_ref()
        .filter_map(|id| library.issue(*id))
        .filter(|issue| library.credits.contains_key(&issue.id))
        .take(limit + 1)
        .map(|issue| issue_row(library, creator_id, issue, IssueRowOrder::Recent))
        .collect();
    let more = rows.len() > limit;
    rows.truncate(limit);
    let next = if more {
        rows.last().map(|row| row.issue_id)
    } else {
        None
    };
    (rows, next)
}

fn collection_page(
    library: &CreatorLibrary,
    creator_id: i64,
    ids: &BTreeSet<i64>,
    page: &DetailPage,
    last: impl Fn(&DetailCursor) -> Option<i64>,
    limit: usize,
) -> (Vec<CreatorIssueRow>, Option<i64>) {
    let issue_page_key = match page {
        DetailPage::Legacy(offset) => IssuePage::Legacy(*offset),
        DetailPage::Seek(None) => IssuePage::Seek(None),
        DetailPage::Seek(Some(cursor)) => match last(cursor) {
            Some(last_id) => IssuePage::Seek(Some(last_id)),
            None => return (Vec::new(), None),
        },
    };
    issue_page(library, creator_id, ids, &issue_page_key, limit)
}

pub(super) fn compute_insights(
    library: &CreatorLibrary,
    creator_id: i64,
    attribution: &Attribution,
    headline_rated: &BTreeSet<i64>,
    aggregates: &[SeriesAggregate],
) -> Option<CreatorInsights> {
    if headline_rated.is_empty() {
        return None;
    }
    let filtered: Vec<SeriesAggregate> = aggregates
        .iter()
        .filter(|aggregate| aggregate.metadata_complete)
        .filter_map(|aggregate| filter_aggregate_to_headline(aggregate, headline_rated))
        .collect();
    let qualifying: Vec<&SeriesAggregate> = filtered.iter().collect();
    let excluded_incomplete = aggregates
        .iter()
        .filter(|aggregate| !aggregate.metadata_complete && !aggregate.rated_issue_ids.is_empty())
        .count() as i64;

    let pick = |key: fn(&SeriesAggregate) -> (f64, String)| -> Option<&SeriesAggregate> {
        qualifying
            .iter()
            .copied()
            .min_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(Ordering::Equal))
    };
    let strongest = pick(|aggregate| {
        (
            -(aggregate.average_rating().unwrap_or(0.0)),
            series_sort_key(aggregate.thread_id),
        )
    });
    let weakest = pick(|aggregate| {
        (
            aggregate.average_rating().unwrap_or(0.0),
            series_sort_key(aggregate.thread_id),
        )
    });
    let most_rated = pick(|aggregate| {
        (
            -(aggregate.rated_issue_count() as f64),
            series_sort_key(aggregate.thread_id),
        )
    });

    let mut issue_insights: Vec<CreatorIssueInsight> = headline_rated
        .iter()
        .copied()
        .filter_map(|id| library.issue(id))
        .map(|issue| CreatorIssueInsight {
            issue_id: issue.id,
            issue_number: issue.issue_number.clone(),
            thread_id: issue.thread_id,
            thread_title: issue.thread_title.clone(),
            effective_rating: *library.ratings.get(&issue.id).unwrap_or(&0.0),
            roles: roles_on_issue(library, creator_id, issue.id),
            sort_key: issue.id.to_string(),
        })
        .collect();
    issue_insights.sort_by_key(|insight| insight.issue_id);

    let mut highest: Vec<CreatorIssueInsight> = issue_insights.to_vec();
    highest.sort_by(|a, b| {
        b.effective_rating
            .partial_cmp(&a.effective_rating)
            .unwrap_or(Ordering::Equal)
            .then(a.thread_id.cmp(&b.thread_id))
            .then(a.issue_id.cmp(&b.issue_id))
    });
    highest.truncate(INDIVIDUAL_ISSUE_LIMIT);
    let highest_ids: HashSet<i64> = highest.iter().map(|insight| insight.issue_id).collect();
    let mut lowest: Vec<CreatorIssueInsight> = issue_insights
        .iter()
        .filter(|insight| !highest_ids.contains(&insight.issue_id))
        .cloned()
        .collect();
    lowest.sort_by(|a, b| {
        a.effective_rating
            .partial_cmp(&b.effective_rating)
            .unwrap_or(Ordering::Equal)
            .then(a.thread_id.cmp(&b.thread_id))
            .then(a.issue_id.cmp(&b.issue_id))
    });
    lowest.truncate(INDIVIDUAL_ISSUE_LIMIT);
    let combined = lowest.is_empty();

    let message = if !qualifying.is_empty() {
        None
    } else {
        let sample_sized: Vec<&SeriesAggregate> = aggregates
            .iter()
            .filter(|aggregate| aggregate.rated_issue_count() >= MIN_SERIES_SAMPLE as i64)
            .collect();
        if sample_sized
            .iter()
            .any(|aggregate| !aggregate.metadata_complete)
        {
            Some(INCOMPLETE_METADATA_SERIES_MESSAGE.to_string())
        } else if !sample_sized.is_empty() {
            Some(NON_HEADLINE_SERIES_MESSAGE.to_string())
        } else {
            Some(INSUFFICIENT_SERIES_MESSAGE.to_string())
        }
    };

    let _ = attribution;
    Some(CreatorInsights {
        min_series_sample: MIN_SERIES_SAMPLE as i64,
        series_sample_met: !qualifying.is_empty(),
        series_message: message,
        excluded_incomplete_series_count: excluded_incomplete,
        individual_issue_limit: INDIVIDUAL_ISSUE_LIMIT as i64,
        individual_issues_combined: combined,
        strongest_series: strongest.map(series_insight),
        weakest_series: weakest.map(series_insight),
        most_rated_series: most_rated.map(series_insight),
        highest_rated_issues: highest,
        lowest_rated_issues: lowest,
    })
}

pub(super) fn build_detail(
    library: &CreatorLibrary,
    creator_key: &str,
    creator_id: i64,
    attribution: &Attribution,
    limit: usize,
    page: DetailPage,
) -> CreatorDetailResponse {
    let mut headline_rated: BTreeSet<i64> = BTreeSet::new();
    let mut read_unrated: BTreeSet<i64> = BTreeSet::new();
    let mut upcoming: BTreeSet<i64> = BTreeSet::new();
    for issue_id in attribution.issue_ids.iter().copied() {
        let Some(issue) = library.issue(issue_id) else {
            continue;
        };
        let rated = library.ratings.contains_key(&issue_id)
            && library
                .credits
                .get(&issue_id)
                .into_iter()
                .flatten()
                .any(|credit| credit.external_id == creator_id && has_headline_role(credit));
        if rated {
            headline_rated.insert(issue_id);
        }
        // One row per issue: an issue is listed once, in precedence order
        // rated > read-not-rated > upcoming. A rated issue owns its row (the
        // row still carries its true read state), so an unread rated issue is
        // never repeated under Upcoming.
        let unrated = !library.ratings.contains_key(&issue_id);
        if issue.status == "read" && unrated {
            read_unrated.insert(issue_id);
        }
        if issue.status == "unread" && unrated {
            upcoming.insert(issue_id);
        }
    }
    let headline_ratings: Vec<f64> = headline_rated
        .iter()
        .filter_map(|id| library.ratings.get(id).copied())
        .collect();
    let summary = CreatorSummaryItem {
        canonical_creator_key: creator_key.to_string(),
        display_name: attribution.display_name.clone(),
        normalized_roles: attribution.roles.iter().cloned().collect(),
        average_rating: (!headline_ratings.is_empty()).then(|| round2(mean(&headline_ratings))),
        ratings_count: headline_ratings.len() as i64,
        read_unrated_count: read_unrated.len() as i64,
        upcoming_count: upcoming.len() as i64,
    };
    let role_stats: Vec<CreatorRoleStat> = attribution
        .roles
        .iter()
        .map(|role| {
            let mut issue_ids = Vec::new();
            for issue_id in attribution.issue_ids.iter().copied() {
                if library
                    .credits
                    .get(&issue_id)
                    .into_iter()
                    .flatten()
                    .any(|credit| credit.external_id == creator_id && credit.roles.contains(role))
                {
                    issue_ids.push(issue_id);
                }
            }
            let role_ratings: Vec<f64> = issue_ids
                .iter()
                .filter_map(|id| library.ratings.get(id).copied())
                .collect();
            CreatorRoleStat {
                role: role.clone(),
                issue_count: issue_ids.len() as i64,
                rated_issue_count: role_ratings.len() as i64,
                average_rating: (!role_ratings.is_empty()).then(|| round2(mean(&role_ratings))),
            }
        })
        .collect();

    let aggregates = aggregate_series(library, creator_id, attribution);
    let series_groups_total = aggregates.len();
    let start = match &page {
        DetailPage::Legacy(offset) => *offset,
        DetailPage::Seek(None) => 0,
        DetailPage::Seek(Some(cursor)) => cursor.series.as_ref().map_or(aggregates.len(), |key| {
            aggregates.partition_point(|row| series_before(&series_key(row), key))
        }),
    };
    let (groups, has_more_series) = page_slice(&aggregates, start, limit);
    let series_next = if has_more_series {
        groups.last().map(series_key)
    } else {
        None
    };
    let series_groups = groups.iter().map(build_series_group).collect();
    let series_groups_complete = !has_more_series;
    let (rated_rows, rated_next) = collection_page(
        library,
        creator_id,
        &headline_rated,
        &page,
        |c| c.rated,
        limit,
    );
    let (read_unrated_rows, read_next) = collection_page(
        library,
        creator_id,
        &read_unrated,
        &page,
        |c| c.read_unrated,
        limit,
    );
    let mut upcoming_issues: Vec<&OwnedIssue> = upcoming
        .iter()
        .copied()
        .filter_map(|id| library.issue(id))
        .filter(|issue| library.credits.contains_key(&issue.id))
        .collect();
    upcoming_issues.sort_by(|a, b| {
        a.queue_position
            .cmp(&b.queue_position)
            .then(a.position.cmp(&b.position))
            .then(a.id.cmp(&b.id))
    });
    let start = match &page {
        DetailPage::Legacy(offset) => *offset,
        DetailPage::Seek(None) => 0,
        DetailPage::Seek(Some(cursor)) => {
            cursor
                .upcoming
                .as_ref()
                .map_or(upcoming_issues.len(), |key| {
                    upcoming_issues.partition_point(|issue| {
                        upcoming_key(issue) <= (key.queue_position, key.position, key.issue_id)
                    })
                })
        }
    };
    let (upcoming_page, has_more_upcoming) = page_slice(&upcoming_issues, start, limit);
    let upcoming_next = if has_more_upcoming {
        upcoming_page.last().map(|issue| UpcomingCursor {
            queue_position: issue.queue_position,
            position: issue.position,
            issue_id: issue.id,
        })
    } else {
        None
    };
    let upcoming_rows = upcoming_page
        .iter()
        .map(|issue| issue_row(library, creator_id, issue, IssueRowOrder::Upcoming))
        .collect();
    let has_next = series_next.is_some()
        || rated_next.is_some()
        || read_next.is_some()
        || upcoming_next.is_some();
    let next_cursor = if has_next {
        Some(match page {
            DetailPage::Legacy(offset) => offset.saturating_add(limit).to_string(),
            DetailPage::Seek(_) => DetailCursor {
                series: series_next,
                rated: rated_next,
                read_unrated: read_next,
                upcoming: upcoming_next,
            }
            .encode(),
        })
    } else {
        None
    };

    CreatorDetailResponse {
        summary,
        coverage: coverage(library),
        role_stats,
        series_groups,
        series_groups_total: series_groups_total as i64,
        series_groups_complete,
        rated_issues: rated_rows,
        rated_population_scope: CreatorRatedPopulationScope::HeadlineRolesOnly,
        headline_roles: HEADLINE_ROLES
            .iter()
            .map(|role| role.to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        read_unrated_issues: read_unrated_rows,
        upcoming_issues: upcoming_rows,
        next_cursor,
        rating_distribution: rating_distribution(&headline_ratings),
        insights: compute_insights(
            library,
            creator_id,
            attribution,
            &headline_rated,
            &aggregates,
        ),
    }
}

pub(super) fn build_series_issues(
    library: &CreatorLibrary,
    creator_id: i64,
    thread_id: i64,
    limit: usize,
    page: IssuePage,
) -> Option<CreatorSeriesIssueListResponse> {
    let attribution = attribution(library, creator_id)?;
    let aggregates = aggregate_series(library, creator_id, &attribution);
    let aggregate = aggregates
        .iter()
        .find(|aggregate| aggregate.thread_id == thread_id)?;
    let group_ids: BTreeSet<i64> = aggregate.rated_issue_ids.iter().copied().collect();
    let (rows, next) = issue_page(library, creator_id, &group_ids, &page, limit);
    let offset = match page {
        IssuePage::Legacy(offset) => offset,
        IssuePage::Seek(_) => 0,
    };
    let next_cursor = next.map(|last| match page {
        IssuePage::Legacy(offset) => offset.saturating_add(limit).to_string(),
        IssuePage::Seek(_) => encode_issue_cursor(last),
    });
    let group = build_series_group(aggregate);
    let total = group.rated_issue_count;
    Some(CreatorSeriesIssueListResponse {
        series_key: group.series_key,
        thread_id: group.thread_id,
        thread_title: group.thread_title,
        roles: group.roles,
        rated_issue_count: total,
        average_rating: group.average_rating,
        lowest_rating: group.lowest_rating,
        highest_rating: group.highest_rating,
        metadata_complete: group.metadata_complete,
        population_scope: group.population_scope,
        total,
        limit: limit as i64,
        offset: offset as i64,
        issues: rows,
        next_cursor,
    })
}
