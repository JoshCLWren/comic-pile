//! Creator list, summaries and comparison.

use super::*;

// ---------------------------------------------------------------------------
// List, summaries and comparison
// ---------------------------------------------------------------------------

pub(super) fn creator_headline_ratings(
    library: &CreatorLibrary,
    creator_id: i64,
    issue_ids: &BTreeSet<i64>,
) -> Vec<f64> {
    issue_ids
        .iter()
        .copied()
        .filter(|id| {
            library.ratings.contains_key(id)
                && library
                    .credits
                    .get(id)
                    .into_iter()
                    .flatten()
                    .any(|credit| credit.external_id == creator_id && has_headline_role(credit))
        })
        .filter_map(|id| library.ratings.get(&id).copied())
        .collect()
}

#[cfg(test)]
pub(super) fn summary_item(
    library: &CreatorLibrary,
    creator_id: i64,
    creator_key: &str,
    attribution: &Attribution,
) -> CreatorSummaryItem {
    let ratings = creator_headline_ratings(library, creator_id, &attribution.issue_ids);
    let read_unrated = attribution
        .issue_ids
        .iter()
        .filter(|id| {
            library
                .issue(**id)
                .map(|issue| issue.status == "read")
                .unwrap_or(false)
                && !library.ratings.contains_key(id)
        })
        .count() as i64;
    // Same one-row-per-issue precedence as creator detail (#7630): a rated
    // unread issue is reported by the rating collections, not repeated as
    // upcoming.
    let upcoming = attribution
        .issue_ids
        .iter()
        .filter(|id| {
            library
                .issue(**id)
                .map(|issue| issue.status == "unread")
                .unwrap_or(false)
                && !library.ratings.contains_key(id)
        })
        .count() as i64;
    CreatorSummaryItem {
        canonical_creator_key: creator_key.to_string(),
        display_name: attribution.display_name.clone(),
        normalized_roles: attribution.roles.iter().cloned().collect(),
        average_rating: (!ratings.is_empty()).then(|| round2(mean(&ratings))),
        ratings_count: ratings.len() as i64,
        read_unrated_count: read_unrated,
        upcoming_count: upcoming,
    }
}

#[allow(dead_code)]
pub(super) fn all_creator_ids(library: &CreatorLibrary) -> BTreeSet<i64> {
    library
        .credits
        .values()
        .flatten()
        .map(|credit| credit.external_id)
        .collect()
}

#[cfg(test)]
pub(super) fn build_list(
    library: &CreatorLibrary,
    search: Option<&str>,
    sort: &str,
    limit: usize,
    offset: usize,
    min_ratings: usize,
) -> CreatorListResponse {
    let mut items: Vec<CreatorListItem> = Vec::new();
    for creator_id in all_creator_ids(library) {
        let Some(attribution) = attribution(library, creator_id) else {
            continue;
        };
        let ratings = creator_headline_ratings(library, creator_id, &attribution.issue_ids);
        if ratings.is_empty() || ratings.len() < min_ratings {
            continue;
        }
        let display_name = attribution.display_name.clone();
        if let Some(needle) = search {
            if !display_name.to_lowercase().contains(&needle.to_lowercase()) {
                continue;
            }
        }
        items.push(CreatorListItem {
            canonical_creator_key: format!("creator:{creator_id}"),
            display_name,
            normalized_roles: attribution.roles.iter().cloned().collect(),
            average_rating: Some(round2(mean(&ratings))),
            ratings_count: ratings.len() as i64,
        });
    }
    match sort {
        "ratings_count" => items.sort_by(|a, b| {
            b.ratings_count
                .cmp(&a.ratings_count)
                .then(
                    a.display_name
                        .to_lowercase()
                        .cmp(&b.display_name.to_lowercase()),
                )
                .then(a.canonical_creator_key.cmp(&b.canonical_creator_key))
        }),
        "average_rating" => items.sort_by(|a, b| {
            let an = a.average_rating.is_none();
            let bn = b.average_rating.is_none();
            an.cmp(&bn)
                .then_with(|| {
                    b.average_rating
                        .unwrap_or(0.0)
                        .partial_cmp(&a.average_rating.unwrap_or(0.0))
                        .unwrap_or(Ordering::Equal)
                })
                .then_with(|| b.ratings_count.cmp(&a.ratings_count))
                .then_with(|| {
                    a.display_name
                        .to_lowercase()
                        .cmp(&b.display_name.to_lowercase())
                })
                .then_with(|| a.canonical_creator_key.cmp(&b.canonical_creator_key))
        }),
        _ => items.sort_by(|a, b| {
            a.display_name
                .to_lowercase()
                .cmp(&b.display_name.to_lowercase())
                .then(a.canonical_creator_key.cmp(&b.canonical_creator_key))
        }),
    }
    let total = items.len();
    let paged = if offset >= items.len() {
        vec![]
    } else {
        items[offset..(offset + limit).min(items.len())].to_vec()
    };
    CreatorListResponse {
        items: paged,
        total: total as i64,
        limit: limit as i64,
        offset: offset as i64,
        next_cursor: None,
        coverage: coverage(library),
    }
}

#[cfg(test)]
pub(super) fn build_summaries(
    library: &CreatorLibrary,
    keys: &[String],
) -> CreatorSummariesResponse {
    let mut summaries = BTreeMap::new();
    for key in keys {
        let Some(creator_id) = parse_creator_key(key) else {
            continue;
        };
        let Some(attribution) = attribution(library, creator_id) else {
            continue;
        };
        summaries.insert(
            key.clone(),
            summary_item(library, creator_id, key, &attribution),
        );
    }
    CreatorSummariesResponse {
        summaries,
        coverage: coverage(library),
    }
}

pub(super) fn distribution_key(rating: f64) -> String {
    if rating == (rating as i64) as f64 {
        (rating as i64).to_string()
    } else {
        rating.to_string()
    }
}

pub(super) fn issue_refs(
    library: &CreatorLibrary,
    issue_ids: &BTreeSet<i64>,
) -> Vec<CreatorComparisonIssueRef> {
    let mut entries: Vec<(bool, String, String, i64, i64, CreatorComparisonIssueRef)> = issue_ids
        .iter()
        .copied()
        .filter_map(|id| library.issue(id).map(|issue| (id, issue)))
        .map(|(id, issue)| {
            (
                false,
                issue.thread_title.to_lowercase(),
                issue.thread_title.clone(),
                issue.thread_id,
                id,
                CreatorComparisonIssueRef {
                    issue_id: id,
                    thread_id: issue.thread_id,
                    thread_title: issue.thread_title.clone(),
                    issue_number: issue.issue_number.clone(),
                    status: issue.status.clone(),
                },
            )
        })
        .collect();
    entries.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.cmp(&b.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(&b.3))
            .then(a.4.cmp(&b.4))
    });
    entries
        .into_iter()
        .take(MAX_ISSUE_REFS)
        .map(|entry| entry.5)
        .collect()
}

pub(super) fn build_comparison(
    library: &CreatorLibrary,
    requested_keys: &[String],
) -> CreatorComparisonResponse {
    let mut comparisons = BTreeMap::new();
    let mut insufficient_data_keys = Vec::new();
    for key in requested_keys {
        let Some(creator_id) = parse_creator_key(key) else {
            continue;
        };
        let Some(attribution) = attribution(library, creator_id) else {
            continue;
        };
        let ratings = creator_headline_ratings(library, creator_id, &attribution.issue_ids);
        let average = (!ratings.is_empty()).then(|| round2(mean(&ratings)));
        let median_value = (!ratings.is_empty()).then(|| round2(median(&ratings)));
        let mut distribution: BTreeMap<String, i64> = BTreeMap::new();
        for rating in &ratings {
            *distribution.entry(distribution_key(*rating)).or_default() += 1;
        }
        let top_rating_rate = (!ratings.is_empty()).then(|| {
            round3(
                ratings.iter().filter(|rating| **rating >= 5.0).count() as f64
                    / ratings.len() as f64,
            )
        });
        let role_stats: Vec<CreatorComparisonRoleStat> = attribution
            .roles
            .iter()
            .map(|role| {
                let ids: Vec<i64> = attribution
                    .issue_ids
                    .iter()
                    .copied()
                    .filter(|id| {
                        library.credits.get(id).into_iter().flatten().any(|credit| {
                            credit.external_id == creator_id && credit.roles.contains(role)
                        })
                    })
                    .collect();
                let role_ratings: Vec<f64> = ids
                    .iter()
                    .filter_map(|id| library.ratings.get(id).copied())
                    .collect();
                CreatorComparisonRoleStat {
                    role: role.clone(),
                    issue_count: ids.len() as i64,
                    rated_issue_count: role_ratings.len() as i64,
                    average_rating: (!role_ratings.is_empty()).then(|| round2(mean(&role_ratings))),
                }
            })
            .collect();

        let aggregates = aggregate_series(library, creator_id, &attribution);
        let mut ranked: Vec<&SeriesAggregate> = aggregates
            .iter()
            .filter(|aggregate| aggregate.rated_issue_count() >= MIN_RATED_FOR_RELIABLE as i64)
            .collect();
        ranked.sort_by(|a, b| {
            b.average_rating()
                .unwrap_or(0.0)
                .partial_cmp(&a.average_rating().unwrap_or(0.0))
                .unwrap_or(Ordering::Equal)
                .then_with(|| b.attributed_issue_count.cmp(&a.attributed_issue_count))
                .then_with(|| {
                    a.thread_title
                        .to_lowercase()
                        .cmp(&b.thread_title.to_lowercase())
                })
                .then_with(|| a.thread_title.cmp(&b.thread_title))
                .then_with(|| a.thread_id.cmp(&b.thread_id))
        });
        let strongest_series: Vec<CreatorComparisonSeriesAggregate> = ranked
            .into_iter()
            .take(MAX_SERIES_AGGREGATES)
            .map(|aggregate| CreatorComparisonSeriesAggregate {
                thread_id: aggregate.thread_id,
                thread_title: aggregate.thread_title.clone(),
                issue_count: aggregate.attributed_issue_count,
                rated_issue_count: aggregate.rated_issue_count(),
                average_rating: aggregate.average_rating().unwrap_or(0.0),
            })
            .collect();

        let unread_ids: BTreeSet<i64> = attribution
            .issue_ids
            .iter()
            .copied()
            .filter(|id| {
                library
                    .issue(*id)
                    .map(|issue| issue.status == "unread")
                    .unwrap_or(false)
            })
            .collect();
        let read_unrated_ids: BTreeSet<i64> = attribution
            .issue_ids
            .iter()
            .copied()
            .filter(|id| {
                library
                    .issue(*id)
                    .map(|issue| issue.status == "read")
                    .unwrap_or(false)
                    && !library.ratings.contains_key(id)
            })
            .collect();
        let insufficient_data = ratings.len() < MIN_RATED_FOR_RELIABLE;
        if insufficient_data {
            insufficient_data_keys.push(key.clone());
        }
        comparisons.insert(
            format!("creator:{creator_id}"),
            CreatorComparisonItem {
                canonical_creator_key: format!("creator:{creator_id}"),
                display_name: attribution.display_name.clone(),
                normalized_roles: attribution.roles.iter().cloned().collect(),
                average_rating: average,
                median_rating: median_value,
                ratings_count: ratings.len() as i64,
                rating_distribution: distribution,
                top_rating_rate,
                role_stats,
                strongest_series,
                min_rated_issues_per_series: MIN_RATED_FOR_RELIABLE as i64,
                unread_upcoming_count: unread_ids.len() as i64,
                read_unrated_count: read_unrated_ids.len() as i64,
                unread_issue_refs: issue_refs(library, &unread_ids),
                read_unrated_issue_refs: issue_refs(library, &read_unrated_ids),
                max_issue_refs_per_group: MAX_ISSUE_REFS as i64,
                insufficient_data,
            },
        );
    }
    let library_coverage = coverage(library);
    CreatorComparisonResponse {
        comparisons,
        coverage: CreatorComparisonCoverage {
            rated_issues_total: library_coverage.rated_issues_total,
            rated_issues_with_creator_metadata: library_coverage.rated_issues_with_creator_metadata,
            ratings_complete: library_coverage.ratings_complete,
            read_unrated_issues_total: library_coverage.read_unrated_issues_total,
            read_unrated_issues_with_creator_metadata: library_coverage
                .read_unrated_issues_with_creator_metadata,
            read_unrated_complete: library_coverage.read_unrated_complete,
            unread_issues_total: library_coverage.unread_issues_total,
            unread_issues_with_creator_metadata: library_coverage
                .unread_issues_with_creator_metadata,
            upcoming_complete: library_coverage.upcoming_complete,
        },
        insufficient_data_keys,
    }
}
