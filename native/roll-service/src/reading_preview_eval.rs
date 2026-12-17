//! Build a hypothetical personal snapshot for a read-only CBL preview.
//! Eligibility and cycle validation use the same authored entries as Roll.

use crate::option_inputs::{
    OptionInputs, OverlapDecision, Prerequisite, ReadingEntry, ReadingList,
};
use crate::reading_constraints::ThreadEligibility;
use std::collections::{BTreeMap, HashMap};

/// One reader-approved `(continuing_volume_id, waiting_volume_id)` exception.
pub(crate) type Decision = (String, String);

/// The list being previewed: an existing list being updated or a new one.
#[derive(Debug, Clone)]
pub(crate) struct ProposedList {
    pub id: i32,
    pub mode: String,
    pub name: String,
    pub entries: Vec<ReadingEntry>,
}

/// The proposed list takes this preview's answers; every other personal list
/// keeps its own saved gates and overlap decisions.
pub(crate) struct EvalInput<'a> {
    pub inputs: &'a OptionInputs,
    pub prerequisites: Vec<&'a Prerequisite>,
    /// Owned lists other than the proposed one, ascending by id.
    pub owned_lists: Vec<&'a ReadingList>,
    pub proposed: &'a ProposedList,
}

impl EvalInput<'_> {
    pub(crate) fn project(&self, decisions: &[Decision]) -> OptionInputs {
        let mut projected = self.inputs.clone();
        projected.lists = self.owned_lists.iter().copied().cloned().collect();
        projected.lists.push(ReadingList {
            list_id: self.proposed.id,
            name: self.proposed.name.clone(),
            mode: self.proposed.mode.clone(),
            entries: self.proposed.entries.clone(),
            overlap_decisions: self
                .inputs
                .lists
                .iter()
                .filter(|list| list.list_id == self.proposed.id)
                .flat_map(|list| list.overlap_decisions.iter().cloned())
                .chain(
                    decisions
                        .iter()
                        .map(|(continuing, waiting)| OverlapDecision {
                            continuing_volume_id: continuing.clone(),
                            waiting_volume_id: waiting.clone(),
                        }),
                )
                .collect(),
        });
        projected.prerequisites = self.prerequisites.iter().copied().cloned().collect();
        projected
    }
}

/// Preserve preview gate labels without independently recomputing eligibility.
pub(crate) fn evaluate(
    input: &EvalInput<'_>,
    decisions: &[Decision],
) -> Result<BTreeMap<i32, ThreadEligibility>, crate::ApiError> {
    let validated = crate::option_inputs::validated_contained(input.project(decisions))?;
    let projected = validated.inputs();
    let mut gate_ids = HashMap::new();
    for list in &projected.lists {
        let mut hold = None;
        for entry in list.entries.iter().filter(|entry| {
            !entry.skipped && !projected.excluded_issue_ids.contains(&entry.issue_id)
        }) {
            if entry.gate == "hold" {
                hold = Some(entry.issue_id);
            }
            if let Some(id) = hold {
                gate_ids.insert((list.list_id, entry.issue_id), id);
            }
        }
    }
    let mut result = BTreeMap::new();
    for (thread, mut state) in crate::reading_eligibility::evaluate(&validated)? {
        if let Some(issue_id) = state.next_issue_id {
            for blocker in &mut state.blockers {
                match blocker.kind.as_str() {
                    "hold" => {
                        blocker.gate_issue_id = blocker
                            .list_id
                            .and_then(|list| gate_ids.get(&(list, issue_id)).copied())
                    }
                    "after_previous" => blocker.gate_issue_id = Some(issue_id),
                    _ => {}
                }
            }
        }
        result.insert(thread, state);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reading_constraints::Blocker;
    use crate::reading_inputs::{ReadingIssue, ReadingThread};
    use std::collections::{BTreeSet, HashSet};

    // Give every entry its own frontier so the original gate assertions
    // exercise the canonical evaluator, not a preview-only copy of the rules.
    fn list_blockers(
        list_id: i32,
        mode: &str,
        entries: &[ReadingEntry],
        decisions: &[Decision],
        unread: &HashSet<i32>,
        excluded: &BTreeSet<i32>,
        volume_by_issue: &HashMap<i32, Option<&str>>,
    ) -> HashMap<i32, Vec<Blocker>> {
        let mut inputs = OptionInputs {
            excluded_issue_ids: excluded.clone(),
            ..OptionInputs::default()
        };
        for entry in entries {
            let id = entry.issue_id;
            inputs.core.threads.push(ReadingThread {
                id,
                status: "active".into(),
                title: id.to_string(),
            });
            inputs.core.issues.push(ReadingIssue {
                id,
                thread_id: id,
                position: 1,
                issue_number: "1".into(),
                status: if unread.contains(&id) {
                    "unread"
                } else {
                    "read"
                }
                .into(),
                on_sale_date: None,
            });
            if let Some(Some(volume)) = volume_by_issue.get(&id) {
                inputs.thread_volumes.insert(id, (*volume).into());
            }
        }
        let proposed = ProposedList {
            id: list_id,
            mode: mode.into(),
            name: "Preview".into(),
            entries: entries.to_vec(),
        };
        let input = EvalInput {
            inputs: &inputs,
            prerequisites: vec![],
            owned_lists: vec![],
            proposed: &proposed,
        };
        evaluate(&input, decisions)
            .unwrap()
            .into_values()
            .filter(|state| !state.blockers.is_empty())
            .filter_map(|state| Some((state.next_issue_id?, state.blockers)))
            .collect()
    }

    #[test]
    fn preview_uses_authored_frontier_and_keeps_another_lists_overlap() {
        let mut inputs = OptionInputs::default();
        for (id, thread, position) in [(12, 1, 1), (13, 1, 2), (21, 2, 1)] {
            inputs.core.issues.push(ReadingIssue {
                id,
                thread_id: thread,
                position,
                status: "unread".into(),
                issue_number: id.to_string(),
                on_sale_date: None,
            });
        }
        for id in [1, 2] {
            inputs.core.threads.push(ReadingThread {
                id,
                status: "active".into(),
                title: id.to_string(),
            });
            inputs.thread_volumes.insert(id, format!("comicvine:{id}"));
        }
        let other = ReadingList {
            list_id: 5,
            mode: "strict".into(),
            name: "Prior".into(),
            entries: vec![entry(21, "none", false), entry(13, "none", false)],
            overlap_decisions: vec![OverlapDecision {
                continuing_volume_id: "comicvine:1".into(),
                waiting_volume_id: "comicvine:2".into(),
            }],
        };
        let proposed = ProposedList {
            id: 6,
            mode: "strict".into(),
            name: "Black Hammer".into(),
            entries: vec![entry(13, "none", false), entry(12, "none", false)],
        };
        let input = EvalInput {
            inputs: &inputs,
            prerequisites: vec![],
            owned_lists: vec![&other],
            proposed: &proposed,
        };
        let result = evaluate(&input, &[]).unwrap();
        assert_eq!(result[&1].next_issue_id, Some(13));
        assert!(result[&1].eligible);
        inputs.core.issues[1].on_sale_date = Some("2099-01-01".into());
        inputs.as_of_date = chrono::NaiveDate::from_ymd_opt(2026, 12, 16);
        let input = EvalInput {
            inputs: &inputs,
            prerequisites: vec![],
            owned_lists: vec![&other],
            proposed: &proposed,
        };
        let future = evaluate(&input, &[]).unwrap();
        assert_eq!(future[&1].next_issue_id, Some(13));
        assert!(!future[&1].eligible);
        assert_eq!(
            future[&1].blockers[0].release_date.as_deref(),
            Some("2099-01-01")
        );
    }

    #[test]
    fn preview_keeps_saved_target_overlap_when_membership_changes() {
        let mut inputs = OptionInputs::default();
        inputs.lists.push(ReadingList {
            list_id: 9,
            mode: "strict".into(),
            name: "Owned".into(),
            entries: vec![entry(12, "none", false)],
            overlap_decisions: vec![OverlapDecision {
                continuing_volume_id: "comicvine:1".into(),
                waiting_volume_id: "comicvine:2".into(),
            }],
        });
        let proposed = ProposedList {
            id: 9,
            name: "Updated".into(),
            mode: "strict".into(),
            entries: vec![entry(12, "none", false), entry(13, "none", false)],
        };
        let preview = EvalInput {
            inputs: &inputs,
            prerequisites: vec![],
            owned_lists: vec![],
            proposed: &proposed,
        }
        .project(&[]);
        let decisions = &preview.lists[0].overlap_decisions;
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].continuing_volume_id, "comicvine:1");
        assert_eq!(decisions[0].waiting_volume_id, "comicvine:2");
    }

    fn entry(issue_id: i32, gate: &str, skipped: bool) -> ReadingEntry {
        ReadingEntry {
            issue_id,
            gate: gate.to_string(),
            skipped,
        }
    }

    fn volumes<'a>(pairs: &[(i32, Option<&'a str>)]) -> HashMap<i32, Option<&'a str>> {
        pairs.iter().copied().collect()
    }

    #[test]
    fn strict_order_names_every_earlier_unread_issue() {
        let entries = vec![
            entry(1, "none", false),
            entry(2, "none", false),
            entry(3, "none", false),
        ];
        let unread: HashSet<i32> = [1, 2, 3].into();
        let found = list_blockers(
            7,
            "strict",
            &entries,
            &[],
            &unread,
            &BTreeSet::new(),
            &volumes(&[(1, None), (2, None), (3, None)]),
        );
        assert!(!found.contains_key(&1));
        assert_eq!(found[&2][0].waiting_on_issue_ids, vec![1]);
        assert_eq!(found[&3][0].waiting_on_issue_ids, vec![1, 2]);
        assert_eq!(found[&3][0].kind, "strict_order");
    }

    #[test]
    fn overlap_decision_relaxes_only_the_waiting_volume() {
        let entries = vec![
            entry(1, "none", false),
            entry(2, "none", false),
            entry(3, "none", false),
        ];
        let unread: HashSet<i32> = [1, 2, 3].into();
        let decisions = vec![("comicvine:B".to_string(), "comicvine:A".to_string())];
        let found = list_blockers(
            7,
            "strict",
            &entries,
            &decisions,
            &unread,
            &BTreeSet::new(),
            &volumes(&[
                (1, Some("comicvine:A")),
                (2, Some("comicvine:B")),
                (3, Some("comicvine:B")),
            ]),
        );
        assert!(
            !found.contains_key(&2),
            "B continues past waiting A: {found:?}"
        );
        assert_eq!(found[&3][0].waiting_on_issue_ids, vec![2]);
    }

    #[test]
    fn hold_and_after_previous_gates_apply_in_loose_lists() {
        let entries = vec![
            entry(1, "none", false),
            entry(2, "hold", false),
            entry(3, "none", false),
            entry(4, "after_previous", false),
            entry(5, "none", true),
        ];
        let unread: HashSet<i32> = [1, 2, 3, 4, 5].into();
        let found = list_blockers(
            9,
            "loose",
            &entries,
            &[],
            &unread,
            &BTreeSet::new(),
            &volumes(&[]),
        );
        assert_eq!(found[&2][0].kind, "hold");
        assert_eq!(found[&2][0].gate_issue_id, Some(2));
        assert_eq!(found[&3][0].waiting_on_issue_ids, vec![1, 2]);
        assert_eq!(found[&3][0].gate_issue_id, Some(2));
        let after = found[&4]
            .iter()
            .find(|b| b.kind == "after_previous")
            .expect("after_previous gate");
        assert_eq!(after.waiting_on_issue_ids, vec![3]);
        assert_eq!(after.gate_issue_id, Some(4));
        assert!(!found.contains_key(&5), "skipped entries never gate");
    }

    #[test]
    fn excluded_entries_are_dropped_from_the_list() {
        let entries = vec![entry(1, "none", false), entry(2, "none", false)];
        let unread: HashSet<i32> = [1, 2].into();
        let excluded: BTreeSet<i32> = [1].into();
        let found = list_blockers(
            1,
            "strict",
            &entries,
            &[],
            &unread,
            &excluded,
            &volumes(&[]),
        );
        assert!(found.is_empty());
    }

    #[test]
    fn after_previous_skips_excluded_predecessor_in_loose_list() {
        // Issue #4199: named issue handoff should wait for immediately preceding
        // included entry, skipping excluded/skipped entries.
        let entries = vec![
            entry(100, "none", false),
            entry(101, "none", false),
            entry(102, "after_previous", false),
        ];
        let unread: HashSet<i32> = [100, 101, 102].into();
        let excluded: BTreeSet<i32> = [101].into();
        let found = list_blockers(
            42,
            "loose",
            &entries,
            &[],
            &unread,
            &excluded,
            &volumes(&[]),
        );
        // Entry 102 should wait for 100, not 101 (excluded)
        let after = found.get(&102).expect("after_previous blocker expected");
        let blocker = after
            .iter()
            .find(|b| b.kind == "after_previous")
            .expect("after_previous");
        assert_eq!(blocker.waiting_on_issue_ids, vec![100]);
        assert_eq!(blocker.gate_issue_id, Some(102));
    }

    #[test]
    fn loose_list_after_previous_named_handoff_issue_4199() {
        // Issue #4199: loose multi-series list. gate=none entries advance
        // independently; after_previous waits for immediately preceding
        // included entry (BP #19 before SM #20). No derived cross-series gating.
        let entries = vec![
            entry(101, "none", false),           // SM #19 read (not in unread set)
            entry(201, "none", false),           // BP #11 unread
            entry(219, "none", false),           // BP #19 unread - named preceding
            entry(102, "after_previous", false), // SM #20 waits for BP #19
            entry(301, "none", false),           // UXM #5 independent
        ];
        let unread: HashSet<i32> = [201, 219, 102, 301].into();
        let found = list_blockers(
            1000008,
            "loose",
            &entries,
            &[],
            &unread,
            &BTreeSet::new(),
            &volumes(&[]),
        );
        // gate=none entries in a loose list have no derived cross-series blockers
        assert!(
            !found.contains_key(&201),
            "BP #11 should not be blocked: {found:?}"
        );
        assert!(
            !found.contains_key(&219),
            "BP #19 should not be blocked: {found:?}"
        );
        assert!(
            !found.contains_key(&301),
            "UXM #5 should not be blocked: {found:?}"
        );
        // SM #20 blocked by after_previous on BP #19
        let sm20 = found.get(&102).expect("SM #20 should be blocked");
        let after = sm20
            .iter()
            .find(|b| b.kind == "after_previous")
            .expect("after_previous blocker");
        assert_eq!(after.waiting_on_issue_ids, vec![219]);
        assert_eq!(after.gate_issue_id, Some(102));
    }
}
