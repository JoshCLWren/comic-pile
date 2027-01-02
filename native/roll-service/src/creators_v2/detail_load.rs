//! Bounded loader for the creator detail route (#8385): runs the statement in
//! `detail_sql` and shapes its compact document into the response.

use super::detail_sql::detail_sql;
use super::page_cursor::{DetailCursor, SeriesCursor, UpcomingCursor};
use super::*;

/// `[id, thread_id, title, issue_number, status, roles, rating, rated_at
/// microseconds, queue_position, position]`.
#[derive(Deserialize)]
struct IssueTuple(
    i64,
    i64,
    String,
    String,
    String,
    Vec<String>,
    Option<f64>,
    Option<i64>,
    i64,
    i64,
);

/// `[thread_id, title, rated, total, lowest, highest, roles, unread,
/// read_unrated, metadata_complete]`.
#[derive(Deserialize)]
struct SeriesTuple(
    i64,
    String,
    i64,
    f64,
    f64,
    f64,
    Vec<String>,
    i64,
    i64,
    bool,
);

/// `[thread_id, title, rated, total, lowest, highest, roles]` over headline
/// roles only.
#[derive(Deserialize)]
struct PickTuple(i64, String, i64, f64, f64, f64, Vec<String>);

#[derive(Deserialize)]
struct Snapshot {
    attributed: i64,
    provider_name: Option<String>,
    manual_name: Option<String>,
    read_unrated: i64,
    upcoming: i64,
    headline_total: Option<f64>,
    headline_counts: Vec<(f64, i64)>,
    roles: Vec<(String, i64, i64, Option<f64>)>,
    series_total: i64,
    series: Vec<SeriesTuple>,
    incomplete_series: i64,
    sample_incomplete: bool,
    sample_sized: bool,
    picks: Vec<PickTuple>,
    highest: Vec<IssueTuple>,
    lowest: Vec<IssueTuple>,
    rated: Vec<IssueTuple>,
    read: Vec<IssueTuple>,
    next_up: Vec<IssueTuple>,
}

/// Where each lane of the requested page starts. A lane without a cursor
/// position after page one is exhausted and stays closed.
struct Lanes {
    offset: i64,
    series_open: bool,
    series: Option<SeriesCursor>,
    rated_open: bool,
    rated: Option<i64>,
    read_open: bool,
    read: Option<i64>,
    upcoming_open: bool,
    upcoming: Option<UpcomingCursor>,
}

impl Lanes {
    fn of(page: &DetailPage) -> Self {
        let cursor = match page {
            DetailPage::Seek(cursor) => cursor.as_ref(),
            DetailPage::Legacy(_) => None,
        };
        let series = cursor.and_then(|c| c.series.clone());
        let rated = cursor.and_then(|c| c.rated);
        let read = cursor.and_then(|c| c.read_unrated);
        let upcoming = cursor.and_then(|c| c.upcoming.clone());
        let first = cursor.is_none();
        Self {
            offset: match page {
                DetailPage::Legacy(offset) => i64::try_from(*offset).unwrap_or(i64::MAX),
                DetailPage::Seek(_) => 0,
            },
            series_open: first || series.is_some(),
            series,
            rated_open: first || rated.is_some(),
            rated,
            read_open: first || read.is_some(),
            read,
            upcoming_open: first || upcoming.is_some(),
            upcoming,
        }
    }
}

fn sorted_roles(roles: Vec<String>) -> Vec<String> {
    roles
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn average(total: f64, count: i64) -> f64 {
    round2(total / count as f64)
}

fn issue_rows(tuples: Vec<IssueTuple>, order: IssueRowOrder) -> Vec<CreatorIssueRow> {
    tuples
        .into_iter()
        .map(|row| {
            let IssueTuple(
                issue_id,
                thread_id,
                thread_title,
                issue_number,
                status,
                roles,
                effective_rating,
                rated_at,
                queue_position,
                position,
            ) = row;
            CreatorIssueRow {
                issue_id,
                issue_number,
                thread_id,
                thread_title,
                status,
                roles: sorted_roles(roles),
                effective_rating,
                rating_timestamp: rated_at
                    .and_then(DateTime::<Utc>::from_timestamp_micros)
                    .map(|value| iso_timestamp(&value)),
                sort_key: match order {
                    IssueRowOrder::Recent => issue_id.to_string(),
                    IssueRowOrder::Upcoming => {
                        format!("{queue_position:07}:{position:07}:{issue_id}")
                    }
                },
            }
        })
        .collect()
}

/// Keep `limit` rows of a lane fetched with one extra row, and say which row
/// the next page starts after.
fn cut(mut rows: Vec<IssueTuple>, limit: usize) -> (Vec<IssueTuple>, Option<(i64, i64, i64)>) {
    let more = rows.len() > limit;
    rows.truncate(limit);
    let next = rows
        .last()
        .filter(|_| more)
        .map(|row| (row.8, row.9, row.0));
    (rows, next)
}

fn insight_rows(tuples: Vec<IssueTuple>) -> Vec<CreatorIssueInsight> {
    tuples
        .into_iter()
        .map(|row| CreatorIssueInsight {
            issue_id: row.0,
            thread_id: row.1,
            thread_title: row.2,
            issue_number: row.3,
            roles: sorted_roles(row.5),
            effective_rating: row.6.unwrap_or(0.0),
            sort_key: row.0.to_string(),
        })
        .collect()
}

fn series_insight_of(pick: &PickTuple) -> CreatorSeriesInsight {
    let PickTuple(thread_id, title, rated, total, lowest, highest, roles) = pick;
    CreatorSeriesInsight {
        series_key: series_sort_key(*thread_id),
        thread_id: *thread_id,
        thread_title: title.clone(),
        rated_issue_count: *rated,
        average_rating: average(*total, *rated),
        lowest_rating: *lowest,
        highest_rating: *highest,
        roles: sorted_roles(roles.clone()),
        metadata_complete: true,
        sort_key: series_sort_key(*thread_id),
    }
}

fn insights(
    picks: &[PickTuple],
    highest: Vec<IssueTuple>,
    lowest: Vec<IssueTuple>,
    incomplete_series: i64,
    sample_incomplete: bool,
    sample_sized: bool,
) -> CreatorInsights {
    let pick = |key: fn(&PickTuple) -> f64| -> Option<CreatorSeriesInsight> {
        picks
            .iter()
            .min_by(|a, b| {
                key(a)
                    .total_cmp(&key(b))
                    .then_with(|| series_sort_key(a.0).cmp(&series_sort_key(b.0)))
            })
            .map(series_insight_of)
    };
    let series_message = if !picks.is_empty() {
        None
    } else if sample_incomplete {
        Some(INCOMPLETE_METADATA_SERIES_MESSAGE.to_string())
    } else if sample_sized {
        Some(NON_HEADLINE_SERIES_MESSAGE.to_string())
    } else {
        Some(INSUFFICIENT_SERIES_MESSAGE.to_string())
    };
    let lowest = insight_rows(lowest);
    CreatorInsights {
        min_series_sample: MIN_SERIES_SAMPLE as i64,
        series_sample_met: !picks.is_empty(),
        series_message,
        excluded_incomplete_series_count: incomplete_series,
        individual_issue_limit: INDIVIDUAL_ISSUE_LIMIT as i64,
        individual_issues_combined: lowest.is_empty(),
        strongest_series: pick(|row| -average(row.3, row.2)),
        weakest_series: pick(|row| average(row.3, row.2)),
        most_rated_series: pick(|row| -(row.2 as f64)),
        highest_rated_issues: insight_rows(highest),
        lowest_rated_issues: lowest,
    }
}

fn respond(
    snapshot: Snapshot,
    coverage: CreatorSummaryCoverage,
    creator_key: &str,
    display_name: String,
    limit: usize,
    page: &DetailPage,
) -> CreatorDetailResponse {
    let headline_ratings: Vec<f64> = snapshot
        .headline_counts
        .iter()
        .flat_map(|(rating, count)| {
            std::iter::repeat_n(*rating, usize::try_from(*count).unwrap_or(0))
        })
        .collect();
    let headline_count = headline_ratings.len() as i64;
    let headline_average = snapshot
        .headline_total
        .map(|total| average(total, headline_count));
    let mut distribution = rating_distribution(&headline_ratings);
    if let (Some(distribution), Some(mean_rating)) = (distribution.as_mut(), headline_average) {
        // The mean sums in issue order, not in the histogram's rating order.
        distribution.mean_rating = mean_rating;
    }

    let mut role_stats: Vec<CreatorRoleStat> = snapshot
        .roles
        .into_iter()
        .map(|(role, issue_count, rated_issue_count, total)| CreatorRoleStat {
            role,
            issue_count,
            rated_issue_count,
            average_rating: total.map(|total| average(total, rated_issue_count)),
        })
        .collect();
    role_stats.sort_by(|a, b| a.role.cmp(&b.role));

    let mut series = snapshot.series;
    let more_series = series.len() > limit;
    series.truncate(limit);
    let series_next = series
        .last()
        .filter(|_| more_series)
        .map(|row| SeriesCursor {
            rated_issue_count: row.2,
            lower_title: row.1.to_lowercase(),
            title: row.1.clone(),
            thread_id: row.0,
        });
    let series_groups: Vec<CreatorSeriesGroup> = series
        .into_iter()
        .map(|row| {
            let SeriesTuple(
                thread_id,
                thread_title,
                rated_issue_count,
                total,
                lowest,
                highest,
                roles,
                unread_issue_count,
                read_unrated_issue_count,
                metadata_complete,
            ) = row;
            CreatorSeriesGroup {
                series_key: series_sort_key(thread_id),
                thread_id,
                thread_title,
                rated_issue_count,
                average_rating: Some(average(total, rated_issue_count)),
                lowest_rating: Some(lowest),
                highest_rating: Some(highest),
                roles: sorted_roles(roles),
                unread_issue_count,
                read_unrated_issue_count,
                metadata_complete,
                sort_key: format!("{thread_id:012}"),
                population_scope: CreatorSeriesPopulationScope::AllVerifiedCredits,
            }
        })
        .collect();

    let (rated, rated_next) = cut(snapshot.rated, limit);
    let (read, read_next) = cut(snapshot.read, limit);
    let (next_up, upcoming_next) = cut(snapshot.next_up, limit);
    let rated_next = rated_next.map(|key| key.2);
    let read_next = read_next.map(|key| key.2);
    let upcoming_next = upcoming_next.map(|(queue_position, position, issue_id)| UpcomingCursor {
        queue_position,
        position,
        issue_id,
    });
    let has_next = series_next.is_some()
        || rated_next.is_some()
        || read_next.is_some()
        || upcoming_next.is_some();
    let next_cursor = has_next.then(|| match page {
        DetailPage::Legacy(offset) => offset.saturating_add(limit).to_string(),
        DetailPage::Seek(_) => DetailCursor {
            series: series_next,
            rated: rated_next,
            read_unrated: read_next,
            upcoming: upcoming_next,
        }
        .encode(),
    });

    CreatorDetailResponse {
        summary: CreatorSummaryItem {
            canonical_creator_key: creator_key.to_string(),
            display_name,
            normalized_roles: role_stats.iter().map(|stat| stat.role.clone()).collect(),
            average_rating: headline_average,
            ratings_count: headline_count,
            read_unrated_count: snapshot.read_unrated,
            upcoming_count: snapshot.upcoming,
        },
        coverage,
        role_stats,
        series_groups,
        series_groups_total: snapshot.series_total,
        series_groups_complete: !more_series,
        rated_issues: issue_rows(rated, IssueRowOrder::Recent),
        rated_population_scope: CreatorRatedPopulationScope::HeadlineRolesOnly,
        headline_roles: HEADLINE_ROLES
            .iter()
            .map(|role| role.to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        read_unrated_issues: issue_rows(read, IssueRowOrder::Recent),
        upcoming_issues: issue_rows(next_up, IssueRowOrder::Upcoming),
        next_cursor,
        rating_distribution: distribution,
        insights: (headline_count > 0).then(|| {
            insights(
                &snapshot.picks,
                snapshot.highest,
                snapshot.lowest,
                snapshot.incomplete_series,
                snapshot.sample_incomplete,
                snapshot.sample_sized,
            )
        }),
    }
}

/// The detail response for one creator, or `None` when no issue in the
/// reader's library credits them.
pub(super) async fn load_detail(
    state: &AppState,
    user_id: i32,
    creator_key: &str,
    creator_id: i64,
    limit: usize,
    page: DetailPage,
) -> Result<Option<CreatorDetailResponse>, ApiError> {
    let lanes = Lanes::of(&page);
    let wanted = vec![creator_id];
    let headline: Vec<String> = HEADLINE_ROLES.iter().map(|role| role.to_string()).collect();
    let min_sample = MIN_SERIES_SAMPLE as i64;
    let individual_limit = INDIVIDUAL_ISSUE_LIMIT as i64;
    let fetch = limit as i64 + 1;
    let series_rated = lanes.series.as_ref().map(|key| key.rated_issue_count);
    let series_title = lanes.series.as_ref().map(|key| key.title.clone());
    let series_thread = lanes.series.as_ref().map(|key| key.thread_id);
    let upcoming_queue = lanes.upcoming.as_ref().map(|key| key.queue_position);
    let upcoming_position = lanes.upcoming.as_ref().map(|key| key.position);
    let upcoming_id = lanes.upcoming.as_ref().map(|key| key.issue_id);

    let mut connection = checkout(state).await?;
    // Short set-based reads: JIT compilation costs more than it saves (#8294),
    // and `SET LOCAL` dies with this transaction. The detail statement joins
    // CTEs whose row counts the planner cannot know; without statistics it
    // estimates one row and picks nested loops that run for minutes, so those
    // are off for that statement only.
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off; SET LOCAL enable_nestloop = off")
        .await
        .map_err(query_error)?;
    let row = transaction
        .query_one(
            detail_sql().as_str(),
            &[
                &user_id,
                &wanted,
                &creator_id,
                &headline,
                &min_sample,
                &individual_limit,
                &fetch,
                &lanes.offset,
                &lanes.series_open,
                &series_rated,
                &series_title,
                &series_thread,
                &lanes.rated_open,
                &lanes.rated,
                &lanes.read_open,
                &lanes.read,
                &lanes.upcoming_open,
                &upcoming_queue,
                &upcoming_position,
                &upcoming_id,
            ],
        )
        .await
        .map_err(query_error)?;
    crate::db::snapshot_cost::charge_row(&row);
    let mut snapshot: Snapshot = serde_json::from_str(row.get::<_, &str>(0))
        .map_err(|error| ApiError::Internal(format!("creator detail document: {error}")))?;
    let name = snapshot
        .provider_name
        .take()
        .or_else(|| snapshot.manual_name.take());
    let Some(display_name) = name.filter(|_| snapshot.attributed > 0) else {
        return Ok(None);
    };
    transaction
        .batch_execute("SET LOCAL enable_nestloop = on")
        .await
        .map_err(query_error)?;
    let coverage = creators_v2_identity::load_coverage(&*transaction, user_id).await?;
    transaction.commit().await.map_err(query_error)?;
    Ok(Some(respond(
        snapshot,
        coverage,
        creator_key,
        display_name,
        limit,
        &page,
    )))
}
