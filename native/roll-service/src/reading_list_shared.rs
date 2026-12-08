//! Shared helpers for the Reading List write surface, split out of
//! `reading_list.rs` and `reading_list_replacement.rs` so both modules stay
//! under their file-size ratchet caps. These are pure moves: no behavior
//! change.

use crate::reading_list::ReadingListEntry;
use crate::reading_list_replacement::ReplacementEntryView;
use crate::{db, option_inputs, ApiError};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(crate) struct EntryRow {
    pub(crate) issue_id: i32,
    pub(crate) position: i32,
    pub(crate) series_name: String,
    pub(crate) issue_number: String,
    pub(crate) is_checkpoint: bool,
    pub(crate) checkpoint_target_issue_ids: Vec<i32>,
    pub(crate) gate: String,
    pub(crate) skipped: bool,
}

impl EntryRow {
    pub(crate) fn view(&self, saved: bool, manual: bool) -> ReplacementEntryView {
        ReplacementEntryView {
            issue_id: self.issue_id,
            position: self.position,
            series_name: self.series_name.clone(),
            issue_number: self.issue_number.clone(),
            is_checkpoint: self.is_checkpoint,
            checkpoint_target_issue_ids: self.checkpoint_target_issue_ids.clone(),
            gate: self.gate.clone(),
            skipped: self.skipped,
            saved,
            manual,
        }
    }
}

pub(crate) async fn load_entries(
    tx: &tokio_postgres::Transaction<'_>,
    list_id: i32,
) -> Result<Vec<EntryRow>, ApiError> {
    let rows = tx
        .query(
            "SELECT e.issue_id, e.position, t.title, i.issue_number,
                    e.is_checkpoint, e.checkpoint_target_issue_ids::text,
                    e.gate, e.skipped
             FROM custom_cbl_entries e
             JOIN issues i ON i.id = e.issue_id
             JOIN threads t ON t.id = i.thread_id
             WHERE e.list_id = $1
             ORDER BY e.position, e.id",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    rows.into_iter()
        .map(|row| {
            let targets: Vec<i32> =
                serde_json::from_str(&row.get::<_, String>(5)).unwrap_or_default();
            Ok(EntryRow {
                issue_id: row.get(0),
                position: row.get(1),
                series_name: row.get(2),
                issue_number: row.get(3),
                is_checkpoint: row.get(4),
                checkpoint_target_issue_ids: targets,
                gate: row.get(6),
                skipped: row.get(7),
            })
        })
        .collect()
}

pub(crate) fn strict_coverage_warnings(
    inputs: &option_inputs::OptionInputs,
    entries: &[ReadingListEntry],
    mode: &str,
) -> Vec<String> {
    if mode != "strict" {
        return Vec::new();
    }

    let placed: BTreeSet<i32> = entries.iter().map(|entry| entry.issue_id).collect();
    let covered: BTreeSet<i32> = entries
        .iter()
        .filter(|entry| !entry.skipped)
        .map(|entry| entry.issue_id)
        .collect();
    let represented: BTreeSet<i32> = inputs
        .core
        .issues
        .iter()
        .filter(|issue| placed.contains(&issue.id))
        .map(|issue| issue.thread_id)
        .collect();
    let titles: BTreeMap<i32, &str> = inputs
        .core
        .threads
        .iter()
        .map(|thread| (thread.id, thread.title.as_str()))
        .collect();
    let names: BTreeMap<i32, String> = inputs
        .core
        .issues
        .iter()
        .map(|issue| {
            (
                issue.id,
                format!(
                    "{} #{}",
                    titles.get(&issue.thread_id).copied().unwrap_or("Series"),
                    issue.issue_number
                ),
            )
        })
        .collect();

    let mut omitted_counts: BTreeMap<i32, usize> = BTreeMap::new();
    let mut samples: BTreeMap<i32, Vec<String>> = BTreeMap::new();
    for issue in &inputs.core.issues {
        if represented.contains(&issue.thread_id)
            && !covered.contains(&issue.id)
            && issue.status != "read"
            && !inputs.excluded_issue_ids.contains(&issue.id)
        {
            *omitted_counts.entry(issue.thread_id).or_default() += 1;
            let sample = samples.entry(issue.thread_id).or_default();
            if sample.len() < 5 {
                sample.push(
                    names
                        .get(&issue.id)
                        .cloned()
                        .unwrap_or_default()
                        .chars()
                        .take(80)
                        .collect(),
                );
            }
        }
    }

    let affected: Vec<&crate::reading_inputs::ReadingThread> = inputs
        .core
        .threads
        .iter()
        .filter(|thread| omitted_counts.contains_key(&thread.id))
        .collect();
    let mut warnings = Vec::new();
    for thread in affected.iter().take(10) {
        let count = omitted_counts[&thread.id];
        let sample = samples.get(&thread.id).cloned().unwrap_or_default();
        let suffix = if count > sample.len() {
            format!(", … (+{} more)", count - sample.len())
        } else {
            String::new()
        };
        let thread_name: String = thread.title.chars().take(80).collect();
        warnings.push(format!(
            "Strict list omits {count} unread Issues from {thread_name}: {}{}",
            sample.join(", "),
            suffix
        ));
    }
    if affected.len() > 10 {
        warnings.push(format!(
            "Partial coverage also affects {} more Threads.",
            affected.len() - 10
        ));
    }
    warnings
}
