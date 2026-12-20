//! Metric drilldowns.

use super::*;

// ---------------------------------------------------------------------------
// Metric drilldowns
// ---------------------------------------------------------------------------

pub(super) fn paginate<T: Clone>(items: &[T], page: i64, page_size: i64) -> (Vec<T>, CreatorMetricPagination) {
    let total_pages = items.len().div_ceil(page_size as usize) as i64;
    let start = ((page - 1) * page_size) as usize;
    let paged = if start >= items.len() {
        vec![]
    } else {
        items[start..(start + page_size as usize).min(items.len())].to_vec()
    };
    (
        paged,
        CreatorMetricPagination {
            page,
            page_size,
            next_page_token: (page < total_pages).then_some(page + 1),
            total_pages,
        },
    )
}

pub(super) fn drilldown_issue(
    library: &CreatorLibrary,
    creator_id: i64,
    issue_id: i64,
    exclusion_reason: Option<String>,
) -> CreatorMetricIssue {
    let issue = library.issue(issue_id);
    CreatorMetricIssue {
        issue_id,
        thread_id: issue.map(|issue| issue.thread_id).unwrap_or(0),
        thread_title: issue
            .map(|issue| issue.thread_title.clone())
            .unwrap_or_default(),
        issue_number: issue
            .map(|issue| issue.issue_number.clone())
            .unwrap_or_default(),
        status: issue.map(|issue| issue.status.clone()).unwrap_or_default(),
        effective_rating: library.ratings.get(&issue_id).copied(),
        effective_rating_source: None,
        effective_rating_timestamp: library.rating_timestamps.get(&issue_id).map(iso_timestamp),
        creator_roles: roles_on_issue(library, creator_id, issue_id),
        exclusion_reason,
        missing_rating_cause: library.missing_rating_causes.get(&issue_id).cloned(),
    }
}

pub(super) fn empty_calculation() -> CreatorMetricCalculation {
    CreatorMetricCalculation {
        formula: "No ratings available".to_string(),
        numerator: "No rated issues".to_string(),
        denominator: None,
        percentage: None,
    }
}

pub(super) fn base_drilldown(
    metric_type: &str,
    creator_key: &str,
    calculation: CreatorMetricCalculation,
    total_count: i64,
    included: Vec<CreatorMetricIssue>,
    excluded: Vec<CreatorMetricIssue>,
    pagination: CreatorMetricPagination,
) -> CreatorMetricDrilldown {
    CreatorMetricDrilldown {
        metric_type: metric_type.to_string(),
        creator_key: creator_key.to_string(),
        calculation,
        total_count,
        included_issues: included,
        excluded_issues: excluded,
        pagination,
        rating_value: None,
        bucket_count: None,
        bucket_percentage: None,
        role: None,
        role_issue_count: None,
        role_rated_issue_count: None,
        role_average_rating: None,
        series_id: None,
        series_title: None,
        series_issue_count: None,
        series_rated_issue_count: None,
        series_average_rating: None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_drilldown(
    library: &CreatorLibrary,
    creator_id: i64,
    creator_key: &str,
    metric_type: &str,
    role: Option<&str>,
    rating_value: Option<&str>,
    series_key: Option<&str>,
    page: i64,
    page_size: i64,
) -> Result<CreatorMetricDrilldown, ApiError> {
    const VALID: &[&str] = &[
        "average-rating",
        "median-rating",
        "rated-issue-count",
        "five-star-rate",
        "rating-distribution",
        "unread-count",
        "read-unrated-count",
        "role-stats",
        "series-stats",
    ];
    if !VALID.contains(&metric_type) {
        let mut valid_types: Vec<&str> = VALID.to_vec();
        valid_types.sort_unstable();
        let valid_types = format!(
            "{{{}}}",
            valid_types
                .iter()
                .map(|value| format!("'{value}'"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        return Err(bad_request(format!(
            "Invalid metric type: {metric_type}. Valid types: {valid_types}"
        )));
    }
    let Some(attribution) = attribution(library, creator_id) else {
        return Err(not_found(format!(
            "Metric {metric_type} not available for creator {creator_key}"
        )));
    };
    let all_ids: Vec<i64> = attribution.issue_ids.iter().copied().collect();
    let rated_ids: Vec<i64> = all_ids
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
        .collect();
    let ratings: Vec<f64> = rated_ids
        .iter()
        .filter_map(|id| library.ratings.get(id).copied())
        .collect();
    let non_rated: Vec<i64> = all_ids
        .iter()
        .copied()
        .filter(|id| !rated_ids.contains(id))
        .collect();

    let ctx = DrilldownCtx {
        library,
        creator_id,
        creator_key,
        metric_type,
        role,
        rating_value,
        series_key,
        page,
        page_size,
        all_ids,
        rated_ids,
        ratings,
        non_rated,
    };
    match metric_type {
        "average-rating" => drill_average_rating(ctx),
        "median-rating" => drill_median_rating(ctx),
        "rated-issue-count" => drill_rated_issue_count(ctx),
        "five-star-rate" => drill_five_star_rate(ctx),
        "rating-distribution" => drill_rating_distribution(ctx),
        "unread-count" => drill_unread_count(ctx),
        "read-unrated-count" => drill_read_unrated_count(ctx),
        "role-stats" => drill_role_stats(ctx),
        "series-stats" => drill_series_stats(ctx),
        _ => unreachable!("validated above"),
    }
}

/// The values that every metric drilldown reads, computed once in
/// [`build_drilldown`] and moved into the one per-metric function it calls.
pub(super) struct DrilldownCtx<'a> {
    pub(super) library: &'a CreatorLibrary,
    pub(super) creator_id: i64,
    pub(super) creator_key: &'a str,
    pub(super) metric_type: &'a str,
    pub(super) role: Option<&'a str>,
    pub(super) rating_value: Option<&'a str>,
    pub(super) series_key: Option<&'a str>,
    pub(super) page: i64,
    pub(super) page_size: i64,
    pub(super) all_ids: Vec<i64>,
    pub(super) rated_ids: Vec<i64>,
    pub(super) ratings: Vec<f64>,
    pub(super) non_rated: Vec<i64>,
}

/// Why a non-rated issue is left out of the headline statistics.
pub(super) fn headline_exclusion_reason(library: &CreatorLibrary, id: i64) -> String {
        if !library.ratings.contains_key(&id) {
            "No stored effective rating".to_string()
        } else {
            "Creator only credited in a non-headline role excluded from headline stats".to_string()
        }
}
