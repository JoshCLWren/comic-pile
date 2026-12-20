//! Rating metric drilldowns: average, median, rated count, five-star rate and distribution.

use super::*;

/// The `average-rating` drilldown.
pub(super) fn drill_average_rating(ctx: DrilldownCtx<'_>) -> Result<CreatorMetricDrilldown, ApiError> {
    let DrilldownCtx { library, creator_id, creator_key, metric_type, page, page_size, all_ids, rated_ids, ratings, non_rated, .. } = ctx;
    let headline_exclusion = |id: i64| headline_exclusion_reason(library, id);
        if ratings.is_empty() {
            let excluded: Vec<CreatorMetricIssue> = all_ids
                .iter()
                .map(|id| {
                    drilldown_issue(
                        library,
                        creator_id,
                        *id,
                        Some("No stored effective rating".to_string()),
                    )
                })
                .collect();
            return Ok(base_drilldown(
                metric_type,
                creator_key,
                empty_calculation(),
                0,
                vec![],
                excluded,
                paginate::<i64>(&[], page, page_size).1,
            ));
        }
        let points: f64 = ratings.iter().sum();
        let average = points / ratings.len() as f64;
        let calculation = CreatorMetricCalculation {
            formula: format!(
                "{points} total rating points ÷ {} rated issues = {average:.2}★",
                ratings.len()
            ),
            numerator: format!("{points} total rating points"),
            denominator: Some(format!("{} rated issues", ratings.len())),
            percentage: Some(format!("{average:.2}★")),
        };
        let (paged, pagination) = paginate(&rated_ids, page, page_size);
        let included = paged
            .into_iter()
            .map(|id| drilldown_issue(library, creator_id, id, None))
            .collect();
        let excluded = non_rated
            .into_iter()
            .map(|id| drilldown_issue(library, creator_id, id, Some(headline_exclusion(id))))
            .collect();
        Ok(base_drilldown(
            metric_type,
            creator_key,
            calculation,
            ratings.len() as i64,
            included,
            excluded,
            pagination,
        ))
}

/// The `median-rating` drilldown.
pub(super) fn drill_median_rating(ctx: DrilldownCtx<'_>) -> Result<CreatorMetricDrilldown, ApiError> {
    let DrilldownCtx { library, creator_id, creator_key, metric_type, page, page_size, all_ids, rated_ids, ratings, non_rated, .. } = ctx;
    let headline_exclusion = |id: i64| headline_exclusion_reason(library, id);
        if ratings.is_empty() {
            let excluded: Vec<CreatorMetricIssue> = all_ids
                .iter()
                .map(|id| {
                    drilldown_issue(
                        library,
                        creator_id,
                        *id,
                        Some("No stored effective rating".to_string()),
                    )
                })
                .collect();
            return Ok(base_drilldown(
                metric_type,
                creator_key,
                empty_calculation(),
                0,
                vec![],
                excluded,
                paginate::<i64>(&[], page, page_size).1,
            ));
        }
        let mut sorted = rated_ids.clone();
        sorted.sort_by(|a, b| {
            library
                .ratings
                .get(a)
                .copied()
                .partial_cmp(&library.ratings.get(b).copied())
                .unwrap_or(Ordering::Equal)
        });
        let count = sorted.len();
        let middle = count / 2;
        let median_value = median(&ratings);
        let observation = if count % 2 == 1 {
            let value = library.ratings[&sorted[middle]];
            format!("middle value (#{}) = {value}★", middle + 1)
        } else {
            let first = library.ratings[&sorted[middle - 1]];
            let second = library.ratings[&sorted[middle]];
            format!(
                "middle observations (#{} and #{}) = {first}★ and {second}★, average = {median_value}★",
                middle, middle + 1
            )
        };
        let median_ids: HashSet<i64> = if count % 2 == 1 {
            HashSet::from([sorted[middle]])
        } else {
            HashSet::from([sorted[middle - 1], sorted[middle]])
        };
        let calculation = CreatorMetricCalculation {
            formula: format!("{count} rated issues sorted by rating\n{observation}"),
            numerator: observation,
            denominator: Some(format!("{count} rated issues")),
            percentage: Some(format!("{median_value:.2}★")),
        };
        let (paged, pagination) = paginate(&sorted, page, page_size);
        let included = paged
            .into_iter()
            .map(|id| {
                drilldown_issue(
                    library,
                    creator_id,
                    id,
                    median_ids
                        .contains(&id)
                        .then(|| "Median observation".to_string()),
                )
            })
            .collect();
        let excluded = non_rated
            .into_iter()
            .map(|id| drilldown_issue(library, creator_id, id, Some(headline_exclusion(id))))
            .collect();
        Ok(base_drilldown(
            metric_type,
            creator_key,
            calculation,
            count as i64,
            included,
            excluded,
            pagination,
        ))
}

/// The `rated-issue-count` drilldown.
pub(super) fn drill_rated_issue_count(ctx: DrilldownCtx<'_>) -> Result<CreatorMetricDrilldown, ApiError> {
    let DrilldownCtx { library, creator_id, creator_key, metric_type, page, page_size, rated_ids, non_rated, .. } = ctx;
    let headline_exclusion = |id: i64| headline_exclusion_reason(library, id);
        let calculation = CreatorMetricCalculation {
            formula: format!("{} rated issues", rated_ids.len()),
            numerator: format!("{} rated issues", rated_ids.len()),
            denominator: None,
            percentage: None,
        };
        let (paged, pagination) = paginate(&rated_ids, page, page_size);
        let included = paged
            .into_iter()
            .map(|id| drilldown_issue(library, creator_id, id, None))
            .collect();
        let excluded = non_rated
            .into_iter()
            .map(|id| drilldown_issue(library, creator_id, id, Some(headline_exclusion(id))))
            .collect();
        Ok(base_drilldown(
            metric_type,
            creator_key,
            calculation,
            rated_ids.len() as i64,
            included,
            excluded,
            pagination,
        ))
}

/// The `five-star-rate` drilldown.
pub(super) fn drill_five_star_rate(ctx: DrilldownCtx<'_>) -> Result<CreatorMetricDrilldown, ApiError> {
    let DrilldownCtx { library, creator_id, creator_key, metric_type, page, page_size, all_ids, rated_ids, ratings, non_rated, .. } = ctx;
    let headline_exclusion = |id: i64| headline_exclusion_reason(library, id);
        if ratings.is_empty() {
            let excluded: Vec<CreatorMetricIssue> = all_ids
                .iter()
                .map(|id| {
                    drilldown_issue(
                        library,
                        creator_id,
                        *id,
                        Some("No stored effective rating".to_string()),
                    )
                })
                .collect();
            let mut result = base_drilldown(
                metric_type,
                creator_key,
                empty_calculation(),
                0,
                vec![],
                excluded,
                paginate::<i64>(&[], page, page_size).1,
            );
            result.calculation.percentage = Some("0%".to_string());
            return Ok(result);
        }
        let five_star: Vec<i64> = rated_ids
            .iter()
            .copied()
            .filter(|id| library.ratings.get(id).is_some_and(|rating| *rating >= 5.0))
            .collect();
        let rate = five_star.len() as f64 / ratings.len() as f64 * 100.0;
        let calculation = CreatorMetricCalculation {
            formula: format!(
                "{} five-star ratings ÷ {} rated issues = {rate:.1}%",
                five_star.len(),
                ratings.len()
            ),
            numerator: format!("{} five-star ratings", five_star.len()),
            denominator: Some(format!("{} rated issues", ratings.len())),
            percentage: Some(format!("{rate:.1}%")),
        };
        let (paged, pagination) = paginate(&five_star, page, page_size);
        let included = paged
            .into_iter()
            .map(|id| drilldown_issue(library, creator_id, id, None))
            .collect();
        let mut excluded: Vec<CreatorMetricIssue> = rated_ids
            .iter()
            .filter(|id| !five_star.contains(id))
            .map(|id| {
                let rating = library.ratings.get(id).copied().unwrap_or(0.0);
                drilldown_issue(
                    library,
                    creator_id,
                    *id,
                    Some(format!("Rated {rating}★, not 5★")),
                )
            })
            .collect();
        excluded.extend(
            non_rated.into_iter().map(|id| {
                drilldown_issue(library, creator_id, id, Some(headline_exclusion(id)))
            }),
        );
        Ok(base_drilldown(
            metric_type,
            creator_key,
            calculation,
            five_star.len() as i64,
            included,
            excluded,
            pagination,
        ))
}

/// The `rating-distribution` drilldown.
pub(super) fn drill_rating_distribution(ctx: DrilldownCtx<'_>) -> Result<CreatorMetricDrilldown, ApiError> {
    let DrilldownCtx { library, creator_id, creator_key, metric_type, rating_value, page, page_size, all_ids, rated_ids, ratings, non_rated, .. } = ctx;
    let headline_exclusion = |id: i64| headline_exclusion_reason(library, id);
        let Some(raw_value) = rating_value else {
            return Err(bad_request(
                "Rating value is required for rating-distribution metric type",
            ));
        };
        let Ok(target) = raw_value.parse::<f64>() else {
            return Err(bad_request(format!("Invalid rating value: {raw_value}")));
        };
        if ratings.is_empty() {
            let calculation = CreatorMetricCalculation {
                formula: format!("0 of 0 rated issues are exactly {raw_value}★ = 0.0%"),
                numerator: format!("0 issues with {raw_value}★ rating"),
                denominator: Some("0 rated issues".to_string()),
                percentage: Some("0.0%".to_string()),
            };
            let excluded: Vec<CreatorMetricIssue> = all_ids
                .iter()
                .map(|id| {
                    drilldown_issue(
                        library,
                        creator_id,
                        *id,
                        Some("No stored effective rating".to_string()),
                    )
                })
                .collect();
            let mut result = base_drilldown(
                metric_type,
                creator_key,
                calculation,
                0,
                vec![],
                excluded,
                paginate::<i64>(&[], page, page_size).1,
            );
            result.rating_value = Some(raw_value.to_string());
            result.bucket_count = Some(0);
            result.bucket_percentage = Some(0.0);
            return Ok(result);
        }
        let bucket: Vec<i64> = rated_ids
            .iter()
            .copied()
            .filter(|id| {
                library
                    .ratings
                    .get(id)
                    .is_some_and(|rating| *rating == target)
            })
            .collect();
        let percentage = bucket.len() as f64 / ratings.len() as f64 * 100.0;
        let calculation = CreatorMetricCalculation {
            formula: format!(
                "{} of {} rated issues are exactly {raw_value}★ = {percentage:.1}%",
                bucket.len(),
                ratings.len()
            ),
            numerator: format!("{} issues with {raw_value}★ rating", bucket.len()),
            denominator: Some(format!("{} rated issues", ratings.len())),
            percentage: Some(format!("{percentage:.1}%")),
        };
        let (paged, pagination) = paginate(&bucket, page, page_size);
        let included = paged
            .into_iter()
            .map(|id| drilldown_issue(library, creator_id, id, None))
            .collect();
        let mut excluded: Vec<CreatorMetricIssue> = rated_ids
            .iter()
            .filter(|id| {
                library
                    .ratings
                    .get(id)
                    .is_some_and(|rating| *rating != target)
            })
            .map(|id| {
                drilldown_issue(
                    library,
                    creator_id,
                    *id,
                    Some(format!(
                        "Rated {}★, not {raw_value}★",
                        library.ratings.get(id).copied().unwrap_or(0.0)
                    )),
                )
            })
            .collect();
        excluded.extend(
            non_rated.into_iter().map(|id| {
                drilldown_issue(library, creator_id, id, Some(headline_exclusion(id)))
            }),
        );
        let mut result = base_drilldown(
            metric_type,
            creator_key,
            calculation,
            ratings.len() as i64,
            included,
            excluded,
            pagination,
        );
        result.rating_value = Some(raw_value.to_string());
        result.bucket_count = Some(bucket.len() as i64);
        result.bucket_percentage = Some(round2(percentage));
        Ok(result)
}
