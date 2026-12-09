//! Volume-identity mismatch evidence for the Queue bootstrap plan.
//!
//! A title disagreement is evidence to explain, not a hard authorization
//! failure: when a reader explicitly selects a volume and the issue identities
//! are verified, the preview must stay reviewable. It must never imply consent,
//! though: no row is pre-selected, so a commit requires explicit approval of
//! individual rows. The reader's thread title is never rewritten here, and an
//! automatic low-confidence result is never silently confirmed.

use serde_json::Value;

/// The `basis` reported to the reader for a Queue bootstrap preview.
///
/// A mismatched title keeps its own basis even when verified rows exist, so
/// the disagreement is always visible as evidence alongside the plan.
pub(crate) fn bootstrap_basis(titles_match: bool, has_exact_match: bool) -> &'static str {
    if !titles_match {
        "queue_thread_bootstrap_volume_identity_mismatch"
    } else if has_exact_match {
        "queue_thread_bootstrap_exact_match"
    } else {
        "queue_thread_bootstrap_no_exact_match"
    }
}

/// Clear pre-selection on every row when the volume title disagrees, so an
/// automatic low-confidence result cannot be silently confirmed: the reader
/// must consciously approve each verified row before it can commit.
pub(crate) fn with_explicit_selection(rows: &mut [Value], titles_match: bool) {
    if titles_match {
        return;
    }
    for row in rows {
        if let Some(object) = row.as_object_mut() {
            object.insert("default_selected".to_owned(), Value::Bool(false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mismatch_basis_is_reported_even_with_verified_rows() {
        assert_eq!(
            bootstrap_basis(false, true),
            "queue_thread_bootstrap_volume_identity_mismatch"
        );
        assert_eq!(
            bootstrap_basis(true, true),
            "queue_thread_bootstrap_exact_match"
        );
        assert_eq!(
            bootstrap_basis(true, false),
            "queue_thread_bootstrap_no_exact_match"
        );
        // No verified rows and a mismatched title still explain the mismatch.
        assert_eq!(
            bootstrap_basis(false, false),
            "queue_thread_bootstrap_volume_identity_mismatch"
        );
    }

    #[test]
    fn mismatch_never_pre_selects_a_verified_row() {
        let mut rows = vec![
            json!({"issue_id": 1, "default_selected": true}),
            json!({"issue_id": 2}),
        ];
        with_explicit_selection(&mut rows, false);
        assert!(rows
            .iter()
            .all(|row| row["default_selected"] == json!(false)));

        let mut matched = vec![json!({"issue_id": 1, "default_selected": true})];
        with_explicit_selection(&mut matched, true);
        assert_eq!(matched[0]["default_selected"], json!(true));
    }
}
