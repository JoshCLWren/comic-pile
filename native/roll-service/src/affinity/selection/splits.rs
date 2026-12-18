//! Chronological and series-grouped fold assignment for the affinity
//! backtest (#7023 slices 2-4). Extracted from `selection` so the
//! family comparison can reuse the identical fold partition.

use super::super::engine::{chronological, PreparedRow};
use super::super::MIN_BACKTEST_ROWS;

/// 60/20/20 of the row total, always leaving at least one group for
/// validation and one for test. Returns `(train_groups, val_groups)`
/// group counts (validation ends at `val_groups`, test takes the rest),
/// or `None` when fewer than three groups exist.
pub(super) fn assign_group_counts(sizes: &[usize]) -> Option<(usize, usize)> {
    if sizes.len() < 3 {
        return None;
    }
    let total: usize = sizes.iter().sum();
    let total = total as f64;
    let mut cum = 0usize;
    let mut train_groups = sizes.len() - 2;
    for (idx, count) in sizes.iter().enumerate() {
        cum += count;
        if cum as f64 >= 0.6 * total {
            train_groups = (idx + 1).clamp(1, sizes.len() - 2);
            break;
        }
    }
    let mut cum = sizes[..train_groups].iter().sum::<usize>();
    let mut val_groups = sizes.len() - 1;
    for (idx, count) in sizes
        .iter()
        .enumerate()
        .skip(train_groups)
        .take(sizes.len() - 1 - train_groups)
    {
        cum += count;
        if cum as f64 >= 0.8 * total {
            val_groups = idx + 1;
            break;
        }
    }
    Some((train_groups, val_groups))
}

/// Chronological 60/20/20 split that never divides a `(rated_at, batch)`
/// group. Returns `(train_end, validation_end)` row indexes into the
/// chronologically sorted rows, or `None` when any section would be empty
/// or the history is below `MIN_BACKTEST_ROWS`.
pub(super) fn chronological_split(rows: &[PreparedRow]) -> Option<(usize, usize)> {
    if rows.len() < MIN_BACKTEST_ROWS {
        return None;
    }
    let mut groups: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let key = (&rows[i].rated_at, &rows[i].batch_id);
        let mut j = i + 1;
        while j < rows.len() && (&rows[j].rated_at, &rows[j].batch_id) == key {
            j += 1;
        }
        groups.push(j - i);
        i = j;
    }
    let (train_groups, val_groups) = assign_group_counts(&groups)?;
    let train_end: usize = groups[..train_groups].iter().sum();
    let val_end: usize = groups[..val_groups].iter().sum();
    if train_end == 0 || val_end <= train_end || val_end >= rows.len() {
        return None;
    }
    Some((train_end, val_end))
}

/// Grouping key for the series-grouped sensitivity split: the series
/// provenance when present, otherwise the single issue (singleton
/// groups can never straddle either).
fn series_group_key(row: &PreparedRow) -> String {
    match &row.series_id {
        Some(series) if !series.trim().is_empty() => format!("series:{series}"),
        _ => format!("issue:{}", row.issue_id),
    }
}

/// Series-grouped 60/20/20 split (#7023 slice 4): whole series are
/// assigned to exactly one fold, ordered by each series' first rating
/// (then key, deterministically), targeting the same row proportions
/// as the chronological split. Rows inside each fold keep
/// chronological order. `None` when the history is below
/// `MIN_BACKTEST_ROWS` or fewer than three series groups exist.
pub(super) fn series_grouped_split(
    rows: &[PreparedRow],
) -> Option<(Vec<PreparedRow>, Vec<PreparedRow>, Vec<PreparedRow>)> {
    if rows.len() < MIN_BACKTEST_ROWS {
        return None;
    }
    let ordered = chronological(rows);
    let mut first_seen: Vec<(i64, String)> = Vec::new();
    let mut sizes: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for row in &ordered {
        let key = series_group_key(row);
        if !sizes.contains_key(&key) {
            first_seen.push((row.rated_at, key.clone()));
        }
        *sizes.entry(key).or_insert(0) += 1;
    }
    if sizes.len() < 3 {
        return None;
    }
    first_seen.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let ordered_sizes: Vec<usize> = first_seen.iter().map(|(_, k)| sizes[k]).collect();
    let (train_groups, val_groups) = assign_group_counts(&ordered_sizes)?;
    let fold_of: std::collections::BTreeMap<String, usize> = first_seen
        .iter()
        .enumerate()
        .map(|(i, (_, k))| {
            let fold = if i < train_groups {
                0
            } else if i < val_groups {
                1
            } else {
                2
            };
            (k.clone(), fold)
        })
        .collect();
    let mut folds: Vec<Vec<PreparedRow>> = vec![Vec::new(), Vec::new(), Vec::new()];
    for row in ordered {
        folds[fold_of[&series_group_key(&row)]].push(row);
    }
    if folds.iter().any(Vec::is_empty) {
        return None;
    }
    let mut iter = folds.into_iter();
    Some((iter.next()?, iter.next()?, iter.next()?))
}
