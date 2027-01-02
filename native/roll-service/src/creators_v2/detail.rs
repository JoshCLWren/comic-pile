//! Creator page shapes and the series issue view.

use super::page_cursor::{encode_issue_cursor, DetailCursor};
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

/// Use the sorted identifier set directly, rather than building and skipping
/// the old complete vector. A missing continuation after page one is exhausted.
pub(super) fn issue_page(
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
