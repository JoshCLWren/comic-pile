//! Project the same membership and order as a source adoption commit.

use super::{db, ApiError, HashMap, HashSet};
use crate::option_inputs::{ReadingEntry, ReadingList};

pub(super) struct SourceUpdate {
    pub(super) list_id: i32,
    previous_ids: HashSet<i32>,
}

impl SourceUpdate {
    pub(super) async fn load(
        tx: &tokio_postgres::Transaction<'_>,
        user_id: i32,
        source_id: i32,
    ) -> Result<Option<Self>, ApiError> {
        let row = tx
            .query_opt(
                "SELECT sl.custom_cbl_list_id, COALESCE((
                     SELECT array_agg(d.issue_id ORDER BY d.ordinal)
                     FROM cbl_source_link_adopted_issues d WHERE d.link_id = sl.id
                 ), '{}'::integer[])
                 FROM custom_cbl_source_links sl
                 JOIN custom_cbl_lists l ON l.id = sl.custom_cbl_list_id AND l.user_id = sl.user_id
                 WHERE sl.user_id = $1 AND sl.cbl_source_list_id = $2",
                &[&user_id, &source_id],
            )
            .await
            .map_err(db::query_error)?;
        row.map(|row| {
            let previous_ids: HashSet<i32> = row
                .try_get::<_, Vec<i32>>(1)
                .map_err(db::query_error)?
                .into_iter()
                .collect();
            Ok(Self {
                list_id: row.try_get(0).map_err(db::query_error)?,
                previous_ids,
            })
        })
        .transpose()
    }
}

pub(super) fn preview_entries(
    target: Option<&ReadingList>,
    source: Option<&SourceUpdate>,
    selected: &[i32],
) -> Vec<ReadingEntry> {
    let new_entry = |issue_id| ReadingEntry {
        issue_id,
        gate: "none".into(),
        skipped: false,
    };
    if let Some((list, source)) = target
        .zip(source)
        .filter(|(list, source)| list.list_id == source.list_id)
    {
        let wanted: HashSet<_> = selected.iter().copied().collect();
        let mut entries: Vec<_> = list
            .entries
            .iter()
            .filter(|e| !source.previous_ids.contains(&e.issue_id) || wanted.contains(&e.issue_id))
            .cloned()
            .collect();
        let existing: HashSet<_> = entries.iter().map(|e| e.issue_id).collect();
        entries.extend(
            selected
                .iter()
                .copied()
                .filter(|id| !existing.contains(id))
                .map(new_entry),
        );
        return entries;
    }
    // An explicit unrelated list remains a hypothetical replacement.
    let existing: HashMap<_, _> = target
        .into_iter()
        .flat_map(|list| &list.entries)
        .map(|entry| (entry.issue_id, entry))
        .collect();
    selected
        .iter()
        .map(|id| {
            existing
                .get(id)
                .map_or_else(|| new_entry(*id), |e| (*e).clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_update_preserves_personal_order_and_manual_entries() {
        let target = ReadingList {
            list_id: 5,
            mode: "strict".into(),
            name: "My order".into(),
            entries: [
                (13, "hold", false),
                (90, "none", false),
                (12, "none", true),
                (14, "none", false),
            ]
            .into_iter()
            .map(|(issue_id, gate, skipped)| ReadingEntry {
                issue_id,
                gate: gate.into(),
                skipped,
            })
            .collect(),
            overlap_decisions: vec![],
        };
        let source = SourceUpdate {
            list_id: 5,
            previous_ids: [12, 13, 14].into(),
        };
        let selected = [12, 13, 15, 16];
        let updated = preview_entries(Some(&target), Some(&source), &selected);
        let ids = |entries: &[ReadingEntry]| entries.iter().map(|e| e.issue_id).collect::<Vec<_>>();
        assert_eq!(ids(&updated), [13, 90, 12, 15, 16]);
        assert_eq!(updated[0].gate, "hold");
        assert!(updated[2].skipped);
        assert_eq!(updated[3].gate, "none");
        let unrelated = SourceUpdate {
            list_id: 10,
            ..source
        };
        assert_eq!(
            ids(&preview_entries(Some(&target), Some(&unrelated), &selected)),
            selected
        );
        assert_eq!(ids(&preview_entries(None, None, &selected)), selected);
    }
}
