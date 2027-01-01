//! SQL-based aggregation for `GET /api/v2/creators/{creator_key}` (#8385)
//!
//! This module provides a bounded, set-based approach to loading creator detail
//! that avoids the 822KB transfer by using SQL aggregation instead of loading
//! the full library in memory.

use super::*;

/// Load creator detail from SQL, returning bounded results.
///
/// This function replaces the inefficient `load_library` approach for the detail
/// endpoint by performing set-based aggregation directly in the database.
pub(super) async fn load_detail_sql(
    state: &AppState,
    user_id: i32,
    creator_id: i64,
    limit: usize,
    page: &DetailPage,
) -> Result<CreatorDetailResponse, ApiError> {
    let mut connection = checkout(state).await?;
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(query_error)?;
    let connection = &*transaction;

    let coverage = creators_v2_identity::load_coverage(connection, user_id).await?;

    let candidate_threads =
        candidate_threads(connection, user_id, &[creator_id]).await?;

    if candidate_threads.is_empty() {
        transaction.commit().await.map_err(query_error)?;
        return Ok(empty_detail_response(creator_id, coverage));
    }

    let attribution =
        load_attribution(connection, user_id, creator_id, &candidate_threads).await?;

    if attribution.issue_ids.is_empty() {
        transaction.commit().await.map_err(query_error)?;
        return Err(not_found(format!(
            "Creator {} not found in your library",
            creator_id
        )));
    }

    let result = load_detail_data(connection, user_id, creator_id, &attribution, limit, page)
        .await?;

    transaction.commit().await.map_err(query_error)?;
    Ok(result)
}

fn empty_detail_response(creator_id: i64, coverage: CreatorSummaryCoverage) -> CreatorDetailResponse {
    CreatorDetailResponse {
        summary: CreatorSummaryItem {
            canonical_creator_key: format!("creator:{creator_id}"),
            display_name: String::new(),
            normalized_roles: Vec::new(),
            average_rating: None,
            ratings_count: 0,
            read_unrated_count: 0,
            upcoming_count: 0,
        },
        coverage,
        role_stats: Vec::new(),
        series_groups: Vec::new(),
        series_groups_total: 0,
        series_groups_complete: true,
        rated_issues: Vec::new(),
        rated_population_scope: CreatorRatedPopulationScope::HeadlineRolesOnly,
        headline_roles: HEADLINE_ROLES.iter().map(|s| s.to_string()).collect(),
        read_unrated_issues: Vec::new(),
        upcoming_issues: Vec::new(),
        next_cursor: None,
        rating_distribution: None,
        insights: None,
    }
}