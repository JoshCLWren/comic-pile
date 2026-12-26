//! IDs for the three mutually exclusive tag assignment columns.

#[derive(Default)]
pub(super) struct AssignmentTargets {
    pub issues: Vec<i32>,
    pub threads: Vec<i32>,
    pub lists: Vec<i32>,
}

impl AssignmentTargets {
    pub(super) fn from_targets(targets: &[(String, i32)]) -> Self {
        let mut ids = Self::default();
        for (kind, id) in targets {
            match kind.as_str() {
                "Issue" => ids.issues.push(*id),
                "Thread" => ids.threads.push(*id),
                "ReadingList" => ids.lists.push(*id),
                _ => continue, // Removal-only kinds have no arc column.
            }
        }
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::AssignmentTargets;

    #[test]
    fn overlapping_ids_stay_scoped_to_requested_kinds() {
        let ids = AssignmentTargets::from_targets(&[
            ("Issue".into(), 7),
            ("Thread".into(), 7),
            ("Thread".into(), 8),
            ("ReadingList".into(), 9),
            ("ContinuityPlan".into(), 10),
        ]);
        assert_eq!(ids.issues, [7]);
        assert_eq!(ids.threads, [7, 8]);
        assert_eq!(ids.lists, [9]);
    }
}
