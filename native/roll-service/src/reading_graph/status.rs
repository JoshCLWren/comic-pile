//! Compact health classification shared by the graph diagnostic and Roll.

use crate::{
    option_inputs::OptionInputs, reading_constraints::ValidatedReadingInputs,
};
use serde::Serialize;

/// Compact health of one loaded Reading List snapshot.
///
/// The same classification backs the full graph diagnostic and the Roll
/// eligible-pool projection, so the two surfaces can never disagree about
/// whether the snapshot is healthy, contains a persisted cycle, or has an
/// unresolved reference no evaluator may run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadingGraphStatus {
    /// The canonical validator accepted the snapshot.
    Ok,
    /// A persisted cycle was isolated; unaffected series stay usable.
    Cycle,
    /// The snapshot has unresolved references; nothing may be evaluated.
    Invalid,
}

impl ReadingGraphStatus {
    /// Classify a snapshot exactly as the graph resource reports it.
    ///
    /// `invalid` wins because an unresolved reference makes every derived
    /// answer untrustworthy. A contained cycle is still a real problem even
    /// when the die has eligible candidates, so it is never hidden behind a
    /// non-empty pool. Without a validation result health cannot be proven,
    /// so the classification fails closed to `invalid` instead of claiming
    /// `ok`.
    pub(crate) fn of(
        inputs: &OptionInputs,
        validated: Option<&ValidatedReadingInputs>,
    ) -> Self {
        if !inputs.unresolved.is_empty() {
            Self::Invalid
        } else {
            match validated {
                Some(validated) if validated.graph_problem().is_some() => Self::Cycle,
                Some(_) => Self::Ok,
                None => Self::Invalid,
            }
        }
    }

    /// Stable wire spelling used by log fields and string status fields.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Cycle => "cycle",
            Self::Invalid => "invalid",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        option_inputs::{Prerequisite, ReadingEntry, ReadingList, UnresolvedReference},
        reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility},
    };
    use std::collections::{BTreeMap, BTreeSet};

    /// Two issues in one strict list plus a reader prerequisite that reverses
    /// the list order: the stored constraints close a real cycle.
    fn cyclic_inputs() -> OptionInputs {
        OptionInputs {
            core: CoreReadingInputs {
                threads: vec![ReadingThread {
                    id: 8,
                    status: "active".into(),
                    title: "B.P.R.D.".into(),
                }],
                issues: vec![
                    ReadingIssue {
                        id: 11,
                        thread_id: 8,
                        position: 1,
                        status: "unread".into(),
                        issue_number: "130".into(),
                    },
                    ReadingIssue {
                        id: 14,
                        thread_id: 8,
                        position: 2,
                        status: "unread".into(),
                        issue_number: "142".into(),
                    },
                ],
                stored: vec![StoredThreadEligibility {
                    thread_id: 8,
                    next_issue_id: Some(11),
                    is_blocked: false,
                    queue_position: 1,
                }],
            },
            thread_volumes: BTreeMap::new(),
            lists: vec![ReadingList {
                list_id: 7,
                mode: "strict".into(),
                name: "Julix".into(),
                entries: vec![
                    ReadingEntry {
                        issue_id: 14,
                        gate: "none".into(),
                        skipped: false,
                    },
                    ReadingEntry {
                        issue_id: 11,
                        gate: "none".into(),
                        skipped: false,
                    },
                ],
                overlap_decisions: vec![],
            }],
            prerequisites: vec![Prerequisite {
                prerequisite_id: 5,
                source_issue_id: 11,
                target_issue_id: 14,
                origin: "reader".into(),
                provenance: vec![],
            }],
            excluded_issue_ids: BTreeSet::new(),
            unresolved: vec![],
            roll_tag_filter: None,
            roll_filter_issue_tag_hits: BTreeMap::new(),
        }
    }

    fn healthy_inputs() -> OptionInputs {
        let mut inputs = cyclic_inputs();
        inputs.prerequisites.clear();
        inputs.lists[0].entries.truncate(1);
        inputs
    }

    fn contained(inputs: &OptionInputs) -> ValidatedReadingInputs {
        ValidatedReadingInputs::contained(
            inputs.clone(),
            &BTreeMap::from([(7, "Julix".to_string())]),
        )
        .expect("contained snapshot")
    }

    #[test]
    fn status_parity_covers_healthy_cyclic_and_invalid_snapshots() {
        // Healthy: the canonical validator accepted the snapshot.
        let healthy = healthy_inputs();
        let validated = contained(&healthy);
        assert_eq!(
            ReadingGraphStatus::of(&healthy, Some(&validated)),
            ReadingGraphStatus::Ok
        );
        assert_eq!(
            crate::reading_graph::project(&healthy, &validated, None).status,
            ReadingGraphStatus::Ok
        );

        // Cycle: list order and the reader prerequisite disagree, yet the
        // graph is contained rather than failed closed.
        let cyclic = cyclic_inputs();
        let validated = contained(&cyclic);
        assert!(validated.graph_problem().is_some());
        assert_eq!(
            ReadingGraphStatus::of(&cyclic, Some(&validated)),
            ReadingGraphStatus::Cycle
        );
        assert_eq!(
            crate::reading_graph::project(&cyclic, &validated, None).status,
            ReadingGraphStatus::Cycle
        );

        // Invalid: an unresolved reference is never healthy, and without a
        // validation result the classification fails closed instead of
        // guessing.
        let mut invalid = healthy;
        invalid.unresolved.push(UnresolvedReference {
            kind: "list_entry",
            object_id: 999,
        });
        assert_eq!(
            ReadingGraphStatus::of(&invalid, None),
            ReadingGraphStatus::Invalid
        );
        assert_eq!(
            crate::reading_graph::invalid_response(&invalid).status,
            ReadingGraphStatus::Invalid
        );
    }
}
