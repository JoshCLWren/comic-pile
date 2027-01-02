//! Structural identity and ordering for constraint edges.
//!
//! Edge order drives cycle-path choice and the capped affected-edge list, so it
//! must not depend on display names embedded in `origin`: diagnostics validate
//! before names are fetched, then validate again once names arrive. Structural
//! endpoints and owning list come first; `origin`/`provenance` only break ties
//! between distinct edges of one list or prerequisite, where the shared prefix
//! keeps their relative order stable.
use super::ConstraintEdge;
use std::cmp::Ordering;

impl ConstraintEdge {
    pub(super) fn new(a: i32, b: i32, origin: &str) -> Self {
        Self {
            source_issue_id: a,
            target_issue_id: b,
            origin: origin.into(),
            prerequisite_origin: None,
            provenance: vec![],
            list_id: None,
        }
    }
    pub(super) fn in_list(a: i32, b: i32, origin: &str, list_id: i32) -> Self {
        Self {
            list_id: Some(list_id),
            ..Self::new(a, b, origin)
        }
    }
}

impl Ord for ConstraintEdge {
    fn cmp(&self, other: &Self) -> Ordering {
        (
            self.source_issue_id,
            self.target_issue_id,
            self.list_id,
            &self.prerequisite_origin,
            &self.origin,
            &self.provenance,
        )
            .cmp(&(
                other.source_issue_id,
                other.target_issue_id,
                other.list_id,
                &other.prerequisite_origin,
                &other.origin,
                &other.provenance,
            ))
    }
}

impl PartialOrd for ConstraintEdge {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
