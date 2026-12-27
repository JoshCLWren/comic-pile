//! Coverage metric drilldowns: unread, read-unrated, role stats and series stats.

use super::*;

/// The `unread-count` drilldown.
pub(super) fn drill_unread_count(ctx: DrilldownCtx<'_>) -> Result<CreatorMetricDrilldown, ApiError> {
    let DrilldownCtx { library, creator_id, creator_key, metric_type, page, page_size, all_ids, .. } = ctx;
        let unread: Vec<i64> = all_ids
            .iter()
            .copied()
            .filter(|id| {
                library
                    .issue(*id)
                    .is_some_and(|issue| issue.status == "unread")
            })
            .collect();
        let calculation = CreatorMetricCalculation {
            formula: format!("{} unread issues attributed to this creator", unread.len()),
            numerator: format!("{} unread issues", unread.len()),
            denominator: None,
            percentage: None,
        };
        let (paged, pagination) = paginate(&unread, page, page_size);
        let included = paged
            .into_iter()
            .map(|id| drilldown_issue(library, creator_id, id, None))
            .collect();
        let excluded: Vec<CreatorMetricIssue> = all_ids
            .iter()
            .filter(|id| {
                library
                    .issue(**id)
                    .is_some_and(|issue| issue.status == "read")
            })
            .map(|id| {
                drilldown_issue(
                    library,
                    creator_id,
                    *id,
                    Some("Issue is marked as read".to_string()),
                )
            })
            .collect();
        Ok(base_drilldown(
            metric_type,
            creator_key,
            calculation,
            unread.len() as i64,
            included,
            excluded,
            pagination,
        ))
}

/// The `read-unrated-count` drilldown.
pub(super) fn drill_read_unrated_count(ctx: DrilldownCtx<'_>) -> Result<CreatorMetricDrilldown, ApiError> {
    let DrilldownCtx { library, creator_id, creator_key, metric_type, page, page_size, all_ids, .. } = ctx;
        let read_unrated: Vec<i64> = all_ids
            .iter()
            .copied()
            .filter(|id| {
                library
                    .issue(*id)
                    .is_some_and(|issue| issue.status == "read")
                    && !library.ratings.contains_key(id)
            })
            .collect();
        let calculation = CreatorMetricCalculation {
            formula: format!(
                "{} attributed issues are marked read and have no effective rate event",
                read_unrated.len()
            ),
            numerator: format!("{} read issues without ratings", read_unrated.len()),
            denominator: None,
            percentage: None,
        };
        let (paged, pagination) = paginate(&read_unrated, page, page_size);
        let included = paged
            .into_iter()
            .map(|id| {
                drilldown_issue(
                    library,
                    creator_id,
                    id,
                    Some("Read but has no effective rating".to_string()),
                )
            })
            .collect();
        let excluded: Vec<CreatorMetricIssue> = all_ids
            .iter()
            .filter(|id| {
                library
                    .issue(**id)
                    .is_some_and(|issue| issue.status == "unread")
                    || library.ratings.contains_key(*id)
            })
            .map(|id| {
                let reason = if library
                    .issue(*id)
                    .is_some_and(|issue| issue.status == "unread")
                {
                    "Issue is unread"
                } else {
                    "Issue has an effective rating"
                };
                drilldown_issue(library, creator_id, *id, Some(reason.to_string()))
            })
            .collect();
        Ok(base_drilldown(
            metric_type,
            creator_key,
            calculation,
            read_unrated.len() as i64,
            included,
            excluded,
            pagination,
        ))
}

/// The `role-stats` drilldown.
pub(super) fn drill_role_stats(ctx: DrilldownCtx<'_>) -> Result<CreatorMetricDrilldown, ApiError> {
    let DrilldownCtx { library, creator_id, creator_key, metric_type, role, page, page_size, all_ids, .. } = ctx;
        let Some(role) = role else {
            return Err(bad_request("Role is required for role-stats metric type"));
        };
        let role_issues: Vec<i64> = all_ids
            .iter()
            .copied()
            .filter(|id| {
                roles_on_issue(library, creator_id, *id)
                    .iter()
                    .any(|value| value == role)
            })
            .collect();
        if role_issues.is_empty() {
            return Err(not_found(format!(
                "Role {role} not available for creator {creator_key}"
            )));
        }
        let role_ratings: Vec<f64> = role_issues
            .iter()
            .filter_map(|id| library.ratings.get(id).copied())
            .collect();
        let points: f64 = role_ratings.iter().sum();
        let average = (!role_ratings.is_empty()).then_some(points / role_ratings.len() as f64);
        let calculation = CreatorMetricCalculation {
            formula: if let Some(average) = average {
                format!("{role}\n{} credited issues\n{} with effective ratings\n{points} rating points ÷ {} = {average:.2}★", role_issues.len(), role_ratings.len(), role_ratings.len())
            } else {
                format!("{role}\n{} credited issues\n0 with effective ratings\nNo rating data available", role_issues.len())
            },
            numerator: if role_ratings.is_empty() {
                "No rated issues".to_string()
            } else {
                format!("{} rated issues", role_ratings.len())
            },
            denominator: Some(format!("{} total issues", role_issues.len())),
            percentage: average.map(|value| format!("{value:.2}★")),
        };
        let (paged, pagination) = paginate(&role_issues, page, page_size);
        let included = paged
            .into_iter()
            .map(|id| drilldown_issue(library, creator_id, id, None))
            .collect();
        let excluded: Vec<CreatorMetricIssue> = all_ids
            .iter()
            .filter(|id| !role_issues.contains(id))
            .map(|id| {
                drilldown_issue(
                    library,
                    creator_id,
                    *id,
                    Some(format!("Creator not credited as {role} on this issue")),
                )
            })
            .collect();
        let mut result = base_drilldown(
            metric_type,
            creator_key,
            calculation,
            role_issues.len() as i64,
            included,
            excluded,
            pagination,
        );
        result.role = Some(role.to_string());
        result.role_issue_count = Some(role_issues.len() as i64);
        result.role_rated_issue_count = Some(role_ratings.len() as i64);
        result.role_average_rating = average;
        Ok(result)
}

/// The `series-stats` drilldown.
pub(super) fn drill_series_stats(ctx: DrilldownCtx<'_>) -> Result<CreatorMetricDrilldown, ApiError> {
    let DrilldownCtx { library, creator_id, creator_key, metric_type, series_key, page, page_size, all_ids, .. } = ctx;
        let Some(raw_key) = series_key else {
            return Err(bad_request(
                "Series key is required for series-stats metric type",
            ));
        };
        let Some(thread_id) = parse_series_key(raw_key) else {
            return Err(bad_request(format!("Invalid series key: {raw_key}")));
        };
        let series_issues: Vec<i64> = all_ids
            .iter()
            .copied()
            .filter(|id| {
                library
                    .issue(*id)
                    .is_some_and(|issue| issue.thread_id == thread_id)
            })
            .collect();
        if series_issues.is_empty() {
            return Err(not_found(format!(
                "Series {raw_key} not available for creator {creator_key}"
            )));
        }
        let series_ratings: Vec<f64> = series_issues
            .iter()
            .filter_map(|id| library.ratings.get(id).copied())
            .collect();
        let points: f64 = series_ratings.iter().sum();
        let average =
            (!series_ratings.is_empty()).then_some(round2(points / series_ratings.len() as f64));
        let title = series_issues
            .iter()
            .filter_map(|id| library.issue(*id))
            .find(|issue| !issue.thread_title.is_empty())
            .map(|issue| issue.thread_title.clone())
            .unwrap_or_else(|| "Unknown Series".to_string());
        let calculation = CreatorMetricCalculation {
            formula: if let Some(average) = average {
                format!("{title}\n{} attributed issues\n{} with effective ratings\n{points} rating points ÷ {} = {average:.2}★", series_issues.len(), series_ratings.len(), series_ratings.len())
            } else {
                format!("{title}\n{} attributed issues\n0 with effective ratings\nNo rating data available", series_issues.len())
            },
            numerator: if series_ratings.is_empty() {
                "No rated issues".to_string()
            } else {
                format!("{} rated issues", series_ratings.len())
            },
            denominator: Some(format!("{} total issues", series_issues.len())),
            percentage: average.map(|value| format!("{value:.2}★")),
        };
        let (paged, pagination) = paginate(&series_issues, page, page_size);
        let included = paged
            .into_iter()
            .map(|id| drilldown_issue(library, creator_id, id, None))
            .collect();
        let excluded: Vec<CreatorMetricIssue> = all_ids
            .iter()
            .filter(|id| !series_issues.contains(id))
            .map(|id| {
                drilldown_issue(
                    library,
                    creator_id,
                    *id,
                    Some(format!("Issue not part of {title}")),
                )
            })
            .collect();
        let mut result = base_drilldown(
            metric_type,
            creator_key,
            calculation,
            series_issues.len() as i64,
            included,
            excluded,
            pagination,
        );
        result.series_id = Some(thread_id);
        result.series_title = Some(title);
        result.series_issue_count = Some(series_issues.len() as i64);
        result.series_rated_issue_count = Some(series_ratings.len() as i64);
        result.series_average_rating = average;
        Ok(result)
}
