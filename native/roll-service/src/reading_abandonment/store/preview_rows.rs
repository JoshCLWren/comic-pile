//! Typed preview rows for one abandonment operation (#7652).
//!
//! `reading_abandonment_operations.preview` is still written during the
//! transition (dual write); these rows are the typed copy that reads move to.
//! The JSON column is dropped by #7662.

use crate::reading_abandonment::scope::ComputedScope;
use crate::{db, ApiError};
use deadpool_postgres::Transaction;

/// Copy one computed scope into its typed rows. Runs in the operation's
/// transaction, so the JSON column and these rows always agree.
pub(crate) async fn write(
    tx: &Transaction<'_>,
    operation_id: i32,
    scope: &ComputedScope,
) -> Result<(), ApiError> {
    let generation = scope.discard_generation.as_ref();
    let discard_source_list_id = generation.map(|generation| generation.source_list_id);
    let discard_list_id = generation.map(|generation| generation.list_id);
    let discard_adoption_id = generation.map(|generation| generation.adoption_id);
    tx.execute(
        "INSERT INTO reading_abandonment_previews \
             (operation_id, discards_unstarted_adoption, discard_source_list_id, \
              discard_list_id, discard_adoption_id) \
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (operation_id) DO NOTHING",
        &[
            &operation_id,
            &scope.discards_unstarted_adoption,
            &discard_source_list_id,
            &discard_list_id,
            &discard_adoption_id,
        ],
    )
    .await
    .map_err(db::query_error)?;
    write_series(tx, operation_id, scope).await?;
    write_commitments(tx, operation_id, scope).await?;
    write_affected_lists(tx, operation_id, scope).await?;
    write_reachable_issues(tx, operation_id, scope).await
}

/// One row per series plus its four ordered id lists and shared commitments.
async fn write_series(
    tx: &Transaction<'_>,
    operation_id: i32,
    scope: &ComputedScope,
) -> Result<(), ApiError> {
    if scope.series.is_empty() {
        return Ok(());
    }
    let mut positions = Vec::with_capacity(scope.series.len());
    let mut thread_ids = Vec::with_capacity(scope.series.len());
    let mut titles = Vec::with_capacity(scope.series.len());
    let mut kinds = Vec::with_capacity(scope.series.len());
    let mut off_list_counts = Vec::with_capacity(scope.series.len());
    let mut protected_flags = Vec::with_capacity(scope.series.len());
    for (position, series) in scope.series.iter().enumerate() {
        positions.push(position as i32);
        thread_ids.push(series.thread_id);
        titles.push(series.series_title.clone());
        kinds.push(series.scope.clone());
        off_list_counts.push(series.off_list_issue_count);
        protected_flags.push(series.protected);
    }
    tx.execute(
        "INSERT INTO reading_abandonment_preview_series \
             (operation_id, position, thread_id, series_title, scope, \
              off_list_issue_count, protected) \
         SELECT $1, v.position, v.thread_id, v.series_title, v.scope, \
                v.off_list_issue_count, v.protected \
         FROM unnest($2::int[], $3::int[], $4::text[], $5::text[], $6::int[], $7::bool[]) \
              AS v(position, thread_id, series_title, scope, off_list_issue_count, protected) \
         ON CONFLICT (operation_id, position) DO NOTHING",
        &[
            &operation_id,
            &positions,
            &thread_ids,
            &titles,
            &kinds,
            &off_list_counts,
            &protected_flags,
        ],
    )
    .await
    .map_err(db::query_error)?;

    let mut series_positions = Vec::new();
    let mut issue_kinds = Vec::new();
    let mut issue_positions = Vec::new();
    let mut issue_ids = Vec::new();
    for (series_position, series) in scope.series.iter().enumerate() {
        for (kind, ids) in [
            ("issue", &series.issue_ids),
            ("excluded", &series.excluded_issue_ids),
            ("protected", &series.protected_issue_ids),
        ] {
            for (position, issue_id) in ids.iter().enumerate() {
                series_positions.push(series_position as i32);
                issue_kinds.push(kind.to_string());
                issue_positions.push(position as i32);
                issue_ids.push(*issue_id);
            }
        }
    }
    if !issue_ids.is_empty() {
        tx.execute(
            "INSERT INTO reading_abandonment_preview_series_issues \
                 (operation_id, series_position, kind, position, issue_id) \
             SELECT $1, v.series_position, v.kind, v.position, v.issue_id \
             FROM unnest($2::int[], $3::text[], $4::int[], $5::int[]) \
                  AS v(series_position, kind, position, issue_id) \
             ON CONFLICT (operation_id, series_position, kind, position) DO NOTHING",
            &[
                &operation_id,
                &series_positions,
                &issue_kinds,
                &issue_positions,
                &issue_ids,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }

    let mut series_positions = Vec::new();
    let mut entry_positions = Vec::new();
    let mut entry_ids = Vec::new();
    for (series_position, series) in scope.series.iter().enumerate() {
        for (position, entry_id) in series.list_entry_ids.iter().enumerate() {
            series_positions.push(series_position as i32);
            entry_positions.push(position as i32);
            entry_ids.push(*entry_id);
        }
    }
    if !entry_ids.is_empty() {
        tx.execute(
            "INSERT INTO reading_abandonment_preview_series_entries \
                 (operation_id, series_position, position, entry_id) \
             SELECT $1, v.series_position, v.position, v.entry_id \
             FROM unnest($2::int[], $3::int[], $4::int[]) \
                  AS v(series_position, position, entry_id) \
             ON CONFLICT (operation_id, series_position, position) DO NOTHING",
            &[
                &operation_id,
                &series_positions,
                &entry_positions,
                &entry_ids,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }

    let mut series_positions = Vec::new();
    let mut commitment_positions = Vec::new();
    let mut commitment_kinds = Vec::new();
    let mut list_ids = Vec::new();
    let mut names = Vec::new();
    let mut issue_counts = Vec::new();
    for (series_position, series) in scope.series.iter().enumerate() {
        for (position, commitment) in series.shared_commitments.iter().enumerate() {
            series_positions.push(series_position as i32);
            commitment_positions.push(position as i32);
            commitment_kinds.push(commitment.kind.clone());
            list_ids.push(commitment.id);
            names.push(commitment.name.clone());
            issue_counts.push(commitment.issue_count);
        }
    }
    if !list_ids.is_empty() {
        tx.execute(
            "INSERT INTO reading_abandonment_preview_series_commitments \
                 (operation_id, series_position, position, kind, list_id, name, \
                  issue_count) \
             SELECT $1, v.series_position, v.position, v.kind, v.list_id, v.name, \
                    v.issue_count \
             FROM unnest($2::int[], $3::int[], $4::text[], $5::int[], $6::text[], $7::int[]) \
                  AS v(series_position, position, kind, list_id, name, issue_count) \
             ON CONFLICT (operation_id, series_position, position) DO NOTHING",
            &[
                &operation_id,
                &series_positions,
                &commitment_positions,
                &commitment_kinds,
                &list_ids,
                &names,
                &issue_counts,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }
    Ok(())
}

async fn write_commitments(
    tx: &Transaction<'_>,
    operation_id: i32,
    scope: &ComputedScope,
) -> Result<(), ApiError> {
    if scope.shared_commitments.is_empty() {
        return Ok(());
    }
    let mut positions = Vec::with_capacity(scope.shared_commitments.len());
    let mut kinds = Vec::with_capacity(scope.shared_commitments.len());
    let mut list_ids = Vec::with_capacity(scope.shared_commitments.len());
    let mut names = Vec::with_capacity(scope.shared_commitments.len());
    let mut issue_counts = Vec::with_capacity(scope.shared_commitments.len());
    for (position, commitment) in scope.shared_commitments.iter().enumerate() {
        positions.push(position as i32);
        kinds.push(commitment.kind.clone());
        list_ids.push(commitment.id);
        names.push(commitment.name.clone());
        issue_counts.push(commitment.issue_count);
    }
    tx.execute(
        "INSERT INTO reading_abandonment_preview_commitments \
             (operation_id, position, kind, list_id, name, issue_count) \
         SELECT $1, v.position, v.kind, v.list_id, v.name, v.issue_count \
         FROM unnest($2::int[], $3::text[], $4::int[], $5::text[], $6::int[]) \
              AS v(position, kind, list_id, name, issue_count) \
         ON CONFLICT (operation_id, position) DO NOTHING",
        &[
            &operation_id,
            &positions,
            &kinds,
            &list_ids,
            &names,
            &issue_counts,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

async fn write_affected_lists(
    tx: &Transaction<'_>,
    operation_id: i32,
    scope: &ComputedScope,
) -> Result<(), ApiError> {
    if scope.affected_lists.is_empty() {
        return Ok(());
    }
    let mut positions = Vec::with_capacity(scope.affected_lists.len());
    let mut list_ids = Vec::with_capacity(scope.affected_lists.len());
    let mut names = Vec::with_capacity(scope.affected_lists.len());
    let mut source_flags = Vec::with_capacity(scope.affected_lists.len());
    let mut shared_counts = Vec::with_capacity(scope.affected_lists.len());
    for (position, list) in scope.affected_lists.iter().enumerate() {
        positions.push(position as i32);
        list_ids.push(list.id);
        names.push(list.name.clone());
        source_flags.push(list.is_source);
        shared_counts.push(list.shared_issue_count);
    }
    tx.execute(
        "INSERT INTO reading_abandonment_preview_affected_lists \
             (operation_id, position, list_id, name, is_source, shared_issue_count) \
         SELECT $1, v.position, v.list_id, v.name, v.is_source, v.shared_issue_count \
         FROM unnest($2::int[], $3::int[], $4::text[], $5::bool[], $6::int[]) \
              AS v(position, list_id, name, is_source, shared_issue_count) \
         ON CONFLICT (operation_id, position) DO NOTHING",
        &[
            &operation_id,
            &positions,
            &list_ids,
            &names,
            &source_flags,
            &shared_counts,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

async fn write_reachable_issues(
    tx: &Transaction<'_>,
    operation_id: i32,
    scope: &ComputedScope,
) -> Result<(), ApiError> {
    if scope.reachable_issue_ids.is_empty() {
        return Ok(());
    }
    let positions: Vec<i32> = (0..scope.reachable_issue_ids.len())
        .map(|position| position as i32)
        .collect();
    tx.execute(
        "INSERT INTO reading_abandonment_preview_reachable_issues \
             (operation_id, position, issue_id) \
         SELECT $1, v.position, v.issue_id \
         FROM unnest($2::int[], $3::int[]) AS v(position, issue_id) \
         ON CONFLICT (operation_id, position) DO NOTHING",
        &[&operation_id, &positions, &scope.reachable_issue_ids],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
