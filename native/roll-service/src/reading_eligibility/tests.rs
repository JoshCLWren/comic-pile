    use super::*;
    use crate::{
        option_inputs::OptionInputs,
        reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility},
    };
    use std::collections::{BTreeMap, BTreeSet};

    pub(super) fn test_inputs() -> OptionInputs {
        OptionInputs {
            core: CoreReadingInputs {
                threads: vec![
                    ReadingThread {
                        id: 1,
                        status: "active".to_string(),
                        title: "Series A".to_string(),
                    },
                    ReadingThread {
                        id: 2,
                        status: "active".to_string(),
                        title: "Series B".to_string(),
                    },
                ],
                issues: vec![
                    ReadingIssue {
                        id: 10,
                        thread_id: 1,
                        position: 1,
                        status: "read".to_string(),
                        issue_number: "1".to_string(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 11,
                        thread_id: 1,
                        position: 2,
                        status: "unread".to_string(),
                        issue_number: "2".to_string(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 20,
                        thread_id: 2,
                        position: 1,
                        status: "unread".to_string(),
                        issue_number: "1".to_string(),
                        on_sale_date: None,
                    },
                ],
                stored: vec![
                    StoredThreadEligibility {
                        thread_id: 1,
                        next_issue_id: Some(11),
                        is_blocked: false,
                        queue_position: 1,
                    },
                    StoredThreadEligibility {
                        thread_id: 2,
                        next_issue_id: Some(20),
                        is_blocked: false,
                        queue_position: 2,
                    },
                ],
            },
            thread_volumes: BTreeMap::new(),
            lists: vec![],
            prerequisites: vec![],
            excluded_issue_ids: BTreeSet::new(),
            ..Default::default()
        }
    }

    #[test]
    fn evaluate_basic_eligibility() {
        let inputs = test_inputs();
        let validated = ValidatedReadingInputs::new(inputs, &BTreeMap::new()).unwrap();
        let result = evaluate(&validated).unwrap();

        // Series A: issue 10 is read, issue 11 is next unread -> eligible
        assert!(result[&1].eligible);
        assert_eq!(result[&1].next_issue_id, Some(11));

        // Series B: issue 20 is next unread -> eligible
        assert!(result[&2].eligible);
        assert_eq!(result[&2].next_issue_id, Some(20));
    }

    #[test]
    fn evaluate_blocked_by_prerequisite() {
        let mut inputs = test_inputs();
        inputs
            .prerequisites
            .push(crate::option_inputs::Prerequisite {
                prerequisite_id: 1,
                source_issue_id: 11,
                target_issue_id: 20,
                origin: "reader".to_string(),
                provenance: vec!["classification:A".to_string(), "reader".to_string()],
            });

        let validated = ValidatedReadingInputs::new(inputs, &BTreeMap::new()).unwrap();
        let result = evaluate(&validated).unwrap();

        // Series B is now blocked by Series A #2
        assert!(!result[&2].eligible);
        assert_eq!(result[&2].next_issue_id, Some(20));
        assert_eq!(result[&2].blockers.len(), 1);
        assert_eq!(result[&2].blockers[0].kind, "prerequisite");
        assert!(result[&2].blockers[0].waiting_on_issue_ids.contains(&11));
    }

    #[test]
    fn out_of_order_reads_do_not_unlock_julix_later_frontiers() {
        let mut inputs = test_inputs();
        // Abe #31 follows already-read #30 locally, and Acheron follows an
        // already-read Abe #27 in Julix. Neither can bypass unread Abe #2.
        inputs.core.issues[2].position = 2;
        inputs.core.issues[2].issue_number = "31".into();
        inputs.core.issues.push(ReadingIssue {
            id: 21,
            thread_id: 2,
            position: 1,
            status: "read".into(),
            issue_number: "30".into(),
            on_sale_date: None,
        });
        inputs.core.threads.push(ReadingThread {
            id: 3,
            status: "active".into(),
            title: "Sir Edward Grey: Acheron".into(),
        });
        inputs.core.issues.push(ReadingIssue {
            id: 30,
            thread_id: 3,
            position: 1,
            status: "unread".into(),
            issue_number: "1".into(),
            on_sale_date: None,
        });
        inputs.core.stored.push(StoredThreadEligibility {
            thread_id: 3,
            next_issue_id: Some(30),
            is_blocked: false,
            queue_position: 3,
        });
        inputs.core.threads.push(ReadingThread {
            id: 4,
            status: "completed".into(),
            title: "Previously rated Abe #27".into(),
        });
        inputs.core.issues.push(ReadingIssue {
            id: 40,
            thread_id: 4,
            position: 1,
            status: "read".into(),
            issue_number: "27".into(),
            on_sale_date: None,
        });
        inputs.core.stored.push(StoredThreadEligibility {
            thread_id: 4,
            next_issue_id: None,
            is_blocked: false,
            queue_position: 4,
        });
        inputs.lists.push(crate::option_inputs::ReadingList {
            list_id: 2,
            mode: "strict".into(),
            name: "Mignolaverse - Julix".into(),
            entries: [10, 11, 21, 20, 40, 30]
                .into_iter()
                .map(|issue_id| crate::option_inputs::ReadingEntry {
                    issue_id,
                    gate: "none".into(),
                    skipped: false,
                })
                .collect(),
            overlap_decisions: vec![],
        });

        let validated = ValidatedReadingInputs::new(inputs.clone(), &BTreeMap::new()).unwrap();
        let states = evaluate(&validated).unwrap();
        assert!(states[&1].eligible, "Abe #2 should be rollable");
        assert!(!states[&2].eligible, "Abe #31 must wait for Abe #2");
        assert!(
            !states[&3].eligible,
            "Acheron must wait for earlier Julix entries"
        );
        assert!(states[&2].blockers.iter().any(|blocker| {
            blocker.kind == "strict_order" && blocker.waiting_on_issue_ids.contains(&11)
        }));
        assert!(states[&3].blockers.iter().any(|blocker| {
            blocker.kind == "strict_order"
                && blocker.waiting_on_issue_ids.contains(&11)
                && blocker.waiting_on_issue_ids.contains(&20)
        }));
        let eligible = validated.eligible_frontiers().unwrap();
        assert_eq!(eligible.len(), 1);
        assert_eq!(eligible[0].issue_id, 11);

        // Finishing the earliest unread entry releases #31, not Acheron.
        inputs
            .core
            .issues
            .iter_mut()
            .find(|issue| issue.id == 11)
            .unwrap()
            .status = "read".into();
        let validated = ValidatedReadingInputs::new(inputs.clone(), &BTreeMap::new()).unwrap();
        let states = evaluate(&validated).unwrap();
        assert!(states[&2].eligible);
        assert!(!states[&3].eligible);
        inputs
            .core
            .issues
            .iter_mut()
            .find(|issue| issue.id == 20)
            .unwrap()
            .status = "read".into();
        let validated = ValidatedReadingInputs::new(inputs, &BTreeMap::new()).unwrap();
        let states = evaluate(&validated).unwrap();
        assert!(states[&3].eligible);
    }

    #[test]
    fn julix_king_of_fear_waits_for_dead_remembered_and_all_intervening_unread_entries() {
        // Production #3735: source Issue 117250 (The Dead Remembered #2) at
        // Julix position 23 must be the sole eligible frontier. King of Fear #1
        // (source Issue 117275) at position 54 has a satisfied Wild Hunt #8
        // prerequisite, but that read node must not hide older unread entries.
        let mut inputs = test_inputs();
        inputs.core.threads[0].title = "B.P.R.D.: The Dead Remembered".into();
        inputs.core.threads[1].title = "B.P.R.D.: King of Fear".into();
        inputs.core.threads.extend([
            ReadingThread {
                id: 3,
                status: "active".into(),
                title: "B.P.R.D.: Killing Ground".into(),
            },
            ReadingThread {
                id: 4,
                status: "active".into(),
                title: "B.P.R.D.: The Black Goddess".into(),
            },
            ReadingThread {
                id: 5,
                status: "completed".into(),
                title: "Hellboy: The Wild Hunt".into(),
            },
        ]);
        inputs.core.issues[0].issue_number = "1".into();
        inputs.core.issues[1].issue_number = "2".into();
        inputs.core.issues[2].issue_number = "1".into();
        inputs.core.issues.extend([
            ReadingIssue {
                id: 12,
                thread_id: 1,
                position: 3,
                status: "unread".into(),
                issue_number: "3".into(),
                on_sale_date: None,
            },
            ReadingIssue {
                id: 30,
                thread_id: 3,
                position: 1,
                status: "unread".into(),
                issue_number: "1".into(),
                on_sale_date: None,
            },
            ReadingIssue {
                id: 40,
                thread_id: 4,
                position: 5,
                status: "unread".into(),
                issue_number: "5".into(),
                on_sale_date: None,
            },
            ReadingIssue {
                id: 50,
                thread_id: 5,
                position: 8,
                status: "read".into(),
                issue_number: "8".into(),
                on_sale_date: None,
            },
        ]);
        inputs.core.stored[1].queue_position = 320;
        inputs.core.stored.extend([
            StoredThreadEligibility {
                thread_id: 3,
                next_issue_id: Some(30),
                is_blocked: false,
                queue_position: 25,
            },
            StoredThreadEligibility {
                thread_id: 4,
                next_issue_id: Some(40),
                is_blocked: false,
                queue_position: 45,
            },
            StoredThreadEligibility {
                thread_id: 5,
                next_issue_id: None,
                is_blocked: false,
                queue_position: 0,
            },
        ]);
        inputs.lists.push(crate::option_inputs::ReadingList {
            list_id: 2,
            mode: "strict".into(),
            name: "Mignolaverse — Julix Comics (Unread)".into(),
            // Positions 22, 23, 24, 25, 45, 53, 54 in the production list.
            entries: [10, 11, 12, 30, 40, 50, 20]
                .into_iter()
                .map(|issue_id| crate::option_inputs::ReadingEntry {
                    issue_id,
                    gate: "none".into(),
                    skipped: false,
                })
                .collect(),
            overlap_decisions: vec![],
        });
        inputs
            .prerequisites
            .push(crate::option_inputs::Prerequisite {
                prerequisite_id: 1_724_900,
                source_issue_id: 50,
                target_issue_id: 20,
                origin: "reader".into(),
                provenance: vec!["continuity-rule:1715697".into()],
            });

        let validated = ValidatedReadingInputs::new(inputs.clone(), &BTreeMap::new()).unwrap();
        let states = evaluate(&validated).unwrap();
        assert!(states[&1].eligible);
        assert_eq!(states[&1].next_issue_id, Some(11));
        for blocked_thread in [2, 3, 4] {
            assert!(
                !states[&blocked_thread].eligible,
                "thread {blocked_thread} must wait for earlier Julix entries"
            );
        }
        let king = &states[&2];
        let strict = king
            .blockers
            .iter()
            .find(|blocker| blocker.kind == "strict_order")
            .unwrap();
        assert_eq!(strict.waiting_on_issue_ids, vec![11, 12, 30, 40]);
        assert!(
            !king
                .blockers
                .iter()
                .any(|blocker| blocker.kind == "prerequisite"),
            "the already-read Wild Hunt prerequisite is satisfied"
        );
        let eligible = validated.eligible_frontiers().unwrap();
        assert_eq!(eligible.len(), 1);
        assert_eq!(eligible[0].issue_id, 11);
        assert_eq!(eligible[0].thread_id, 1);

        for issue in &mut inputs.core.issues {
            if [11, 12, 30, 40].contains(&issue.id) {
                issue.status = "read".into();
            }
        }
        let validated = ValidatedReadingInputs::new(inputs, &BTreeMap::new()).unwrap();
        assert!(evaluate(&validated).unwrap()[&2].eligible);
        let eligible = validated.eligible_frontiers().unwrap();
        assert_eq!(eligible.len(), 1);
        assert_eq!(eligible[0].issue_id, 20);
    }

    #[test]
    fn approved_volume_overlap_still_exempts_only_its_waiting_volume() {
        let mut inputs = test_inputs();
        inputs.thread_volumes.insert(1, "comicvine:11".into());
        inputs.thread_volumes.insert(2, "comicvine:20".into());
        inputs.lists.push(crate::option_inputs::ReadingList {
            list_id: 2,
            mode: "strict".into(),
            name: "Overlapping volumes".into(),
            entries: [11, 20]
                .into_iter()
                .map(|issue_id| crate::option_inputs::ReadingEntry {
                    issue_id,
                    gate: "none".into(),
                    skipped: false,
                })
                .collect(),
            overlap_decisions: vec![crate::option_inputs::OverlapDecision {
                continuing_volume_id: "comicvine:20".into(),
                waiting_volume_id: "comicvine:11".into(),
            }],
        });
        let validated = ValidatedReadingInputs::new(inputs.clone(), &BTreeMap::new()).unwrap();
        assert!(evaluate(&validated).unwrap()[&2].eligible);
        assert_eq!(validated.eligible_frontiers().unwrap().len(), 2);

        inputs.lists[0].overlap_decisions.clear();
        let validated = ValidatedReadingInputs::new(inputs, &BTreeMap::new()).unwrap();
        assert!(!evaluate(&validated).unwrap()[&2].eligible);
    }

    #[test]
    fn read_hold_does_not_release_later_issue_while_earlier_issue_is_unread() {
        let mut inputs = test_inputs();
        inputs.core.threads.push(ReadingThread {
            id: 3,
            status: "completed".into(),
            title: "Read milestone".into(),
        });
        inputs.core.issues.push(ReadingIssue {
            id: 30,
            thread_id: 3,
            position: 1,
            status: "read".into(),
            issue_number: "milestone".into(),
            on_sale_date: None,
        });
        inputs.core.stored.push(StoredThreadEligibility {
            thread_id: 3,
            next_issue_id: None,
            is_blocked: false,
            queue_position: 3,
        });
        inputs.lists.push(crate::option_inputs::ReadingList {
            list_id: 2,
            mode: "loose".into(),
            name: "Milestone".into(),
            entries: vec![
                crate::option_inputs::ReadingEntry {
                    issue_id: 11,
                    gate: "none".into(),
                    skipped: false,
                },
                crate::option_inputs::ReadingEntry {
                    issue_id: 30,
                    gate: "hold".into(),
                    skipped: false,
                },
                crate::option_inputs::ReadingEntry {
                    issue_id: 20,
                    gate: "none".into(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![],
        });
        let validated = ValidatedReadingInputs::new(inputs, &BTreeMap::new()).unwrap();
        let states = evaluate(&validated).unwrap();
        assert!(states[&1].eligible);
        assert!(!states[&2].eligible);
        assert!(states[&2].blockers.iter().any(|blocker| {
            blocker.kind == "hold" && blocker.waiting_on_issue_ids.contains(&11)
        }));
    }

    #[test]
    fn contained_cycle_blocks_only_the_affected_thread() {
        let mut inputs = test_inputs();
        inputs.core.threads.push(ReadingThread {
            id: 3,
            status: "active".to_string(),
            title: "Unaffected series".to_string(),
        });
        inputs.core.issues.push(ReadingIssue {
            id: 30,
            thread_id: 3,
            position: 1,
            status: "unread".to_string(),
            issue_number: "1".to_string(),
            on_sale_date: None,
        });
        inputs.core.stored.push(StoredThreadEligibility {
            thread_id: 3,
            next_issue_id: None,
            is_blocked: false,
            queue_position: 3,
        });
        // Series order 10 -> 11 conflicts with a strict list that puts 11 first.
        inputs.lists.push(crate::option_inputs::ReadingList {
            list_id: 1,
            mode: "strict".to_string(),
            name: "Curated".to_string(),
            entries: vec![
                crate::option_inputs::ReadingEntry {
                    issue_id: 11,
                    gate: "none".to_string(),
                    skipped: false,
                },
                crate::option_inputs::ReadingEntry {
                    issue_id: 10,
                    gate: "none".to_string(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![],
        });
        let validated = ValidatedReadingInputs::contained(inputs, &BTreeMap::new()).unwrap();
        let result = evaluate(&validated).unwrap();
        assert!(!result[&1].eligible);
        assert_eq!(result[&1].blockers[0].kind, "reading_cycle");
        assert!(result[&1].blockers[0].waiting_on_issue_ids.contains(&10));
        // The unrelated series keeps its normal live frontier.
        assert!(result[&3].eligible);
        assert_eq!(result[&3].next_issue_id, Some(30));
    }
