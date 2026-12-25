//! Unit tests for `reader_context` (moved out to keep the module under its size cap).

use super::*;
use serde_json::json;

#[test]
fn rounding_matches_python_round_half_even_on_exact_binary_value() {
    // Python: round(0.125, 2) == 0.12, round(0.375, 2) == 0.38,
    // round(2.675, 2) == 2.67 (binary value is below the tie).
    assert_eq!(py_round2(0.125), 0.12);
    assert_eq!(py_round2(0.375), 0.38);
    assert_eq!(py_round2(2.675), 2.67);
    assert_eq!(py_round2(3.5), 3.5);
}

#[test]
fn sum_is_compensated_like_cpython() {
    // CPython 3.12+: sum([0.1] * 10) == 1.0 (naive summation gives 0.9999999999999999).
    assert_eq!(py_sum(&[0.1; 10]), 1.0);
    assert_eq!(average(&[]), None);
    assert_eq!(average(&[4.0, 3.5]), Some(3.75));
}

#[test]
fn series_identity_follows_volume_object_then_flat_keys() {
    let nested = json!({"volume": {"id": "42", "name": "  Saga "}});
    assert_eq!(series_identity(&nested), (Some(42), Some("Saga".into())));
    let flat = json!({"volume_id": 7, "volume_name": "Flat"});
    assert_eq!(series_identity(&flat), (Some(7), Some("Flat".into())));
    // A volume object without usable keys does not fall back to flat keys.
    let empty_volume = json!({"volume": {}, "volume_id": 7});
    assert_eq!(series_identity(&empty_volume), (None, None));
    assert_eq!(
        series_identity(&json!({"volume": {"id": "4x"}})),
        (None, None)
    );
}

#[test]
fn explanations_match_python_copy() {
    assert_eq!(
        edge_explanation(
            "dependency",
            "A #1",
            "B #2",
            Some("A"),
            10,
            10,
            20,
            Some("2"),
            None
        ),
        "A #1 can be read now. B #2 waits on it."
    );
    assert_eq!(
        edge_explanation(
            "dependency",
            "A #1",
            "B #2",
            Some("A"),
            20,
            10,
            20,
            Some("2"),
            None
        ),
        "You must read A #1 first"
    );
    assert_eq!(
        edge_explanation(
            "dependency",
            "A #1",
            "B #2",
            Some("A"),
            99,
            10,
            20,
            Some("2"),
            None
        ),
        "A #1 can be read, but blocks B #2"
    );
    assert_eq!(
        edge_explanation(
            "dependency",
            "a missing issue",
            "B #2",
            None,
            99,
            10,
            20,
            None,
            None
        ),
        "This issue can be read"
    );
    assert_eq!(
        edge_explanation(
            "continuity",
            "A #1",
            "B #2",
            None,
            99,
            10,
            20,
            None,
            Some("item_read")
        ),
        "A #1 must be read before B #2"
    );
    assert_eq!(
        edge_explanation(
            "continuity",
            "A #1",
            "B #2",
            None,
            99,
            10,
            20,
            None,
            Some("checkpoint")
        ),
        "B #2 waits on a continuity checkpoint before it can be read"
    );
}
