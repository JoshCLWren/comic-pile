//! Row projections for the affinity backtest (#7503 split from engine.rs).
//!
//! Each projection borrows its input when it would drop nothing, and
//! shares feature values when it must copy, so a backtest no longer deep
//! copies every feature map per family and per fold.

use super::super::{AffinityFeature, FeatureFamily, TagTiming};
use super::PreparedRow;
use std::borrow::Cow;
use std::sync::Arc;

/// The same rows with only the features a compared family admits. Folds are
/// computed before this projection, so every family sees identical rows.
/// Borrows the input when the family admits every feature (#7503): the
/// result is then identical and copying thousands of feature maps per
/// family and fold was most of the per-request CPU.
pub(in crate::affinity) fn project_family(rows: &[PreparedRow], family: FeatureFamily) -> Cow<'_, [PreparedRow]> {
    let admitted = |feature: &Arc<AffinityFeature>| feature.origin.admits(family);
    if rows.iter().all(|row| row.features.values().all(admitted)) {
        return Cow::Borrowed(rows);
    }
    Cow::Owned(
        rows.iter()
            .map(|row| PreparedRow {
                issue_id: row.issue_id.clone(),
                rating: row.rating,
                rated_at: row.rated_at,
                batch_id: row.batch_id.clone(),
                series_id: row.series_id.clone(),
                read_status: row.read_status,
                features: row
                    .features
                    .iter()
                    .filter(|(_, feature)| admitted(feature))
                    .map(|(key, feature)| (key.clone(), Arc::clone(feature)))
                    .collect(),
            })
            .collect(),
    )
}

/// Drop tag-supported features assigned after the row's rating. Provider
/// metadata carries no assignment time and stays (stable backfill, labelled
/// by `TagTiming`), and a proven tag merged into a provider identity is
/// already available through that identity.
pub(in crate::affinity) fn project_timing(rows: &[PreparedRow], timing: TagTiming) -> Cow<'_, [PreparedRow]> {
    let known_then = |row: &PreparedRow, feature: &Arc<AffinityFeature>| {
        feature
            .assigned_at
            .is_none_or(|assigned_at| assigned_at <= row.rated_at)
    };
    match timing {
        TagTiming::Retrospective => Cow::Borrowed(rows),
        TagTiming::AsOfRating
            if rows
                .iter()
                .all(|row| row.features.values().all(|f| known_then(row, f))) =>
        {
            Cow::Borrowed(rows)
        }
        TagTiming::AsOfRating => Cow::Owned(
            rows.iter()
                .map(|row| {
                    let mut projected = row.clone();
                    projected.features.retain(|_, feature| known_then(row, feature));
                    projected
                })
                .collect(),
        ),
    }
}
