//! Positive ownership evidence for a later, conservative adoption discard.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Default, Deserialize, Serialize)]
pub(super) struct CreatedArtifacts {
    pub(super) issue_ids: Vec<i32>,
    pub(super) thread_ids: Vec<i32>,
}

impl CreatedArtifacts {
    /// Keep exact insert-returned IDs across source revisions, even when an
    /// entry is no longer selected. Legacy receipts without this evidence
    /// contribute no IDs: source positions and reuse are not proof of creation.
    pub(super) fn accumulate(mut self, previous: Option<&Value>) -> Self {
        if let Some(previous) = previous
            .and_then(|value| value.get("created_artifacts"))
            .and_then(|value| serde_json::from_value::<Self>(value.clone()).ok())
        {
            self.issue_ids.extend(previous.issue_ids);
            self.thread_ids.extend(previous.thread_ids);
        }
        for ids in [&mut self.issue_ids, &mut self.thread_ids] {
            ids.retain(|id| *id > 0);
            ids.sort_unstable();
            ids.dedup();
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn old_adoption_membership_is_not_creation_evidence() {
        let legacy = json!({"adopted_issue_ids": [10, 11], "created_positions": [0]});
        let recorded = CreatedArtifacts {
            issue_ids: vec![20],
            thread_ids: vec![30],
        }
        .accumulate(Some(&legacy));
        assert_eq!(recorded.issue_ids, [20]);
        assert_eq!(recorded.thread_ids, [30]);

        let prior = json!({
            "adopted_issue_ids": [11],
            "created_artifacts": recorded,
        });
        let updated = CreatedArtifacts {
            issue_ids: vec![20, 21],
            thread_ids: vec![],
        }
        .accumulate(Some(&prior));
        assert_eq!(updated.issue_ids, [20, 21]);
        assert_eq!(updated.thread_ids, [30]);
    }
}
