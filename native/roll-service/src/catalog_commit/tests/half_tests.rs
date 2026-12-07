//! #6342 unit coverage for fractional issue labels in Queue bootstrap plans.
//! Extracted from the inline `tests` module so `catalog_commit.rs` stays under
//! its file-size baseline.

use super::*;

    // -----------------------------------------------------------------------
    // #6342: fractional issue labels in Queue bootstrap plans.
    // -----------------------------------------------------------------------

    fn half_local_row(issue_id: i32, number: &str) -> Value {
        serde_json::json!({
            "issue_id": issue_id,
            "issue_number": number,
            "thread_id": 7,
            "thread_title": "Half Volume",
            "current_mapping_status": null,
            "provider": null,
            "external_id": null,
            "confidence": null,
            "_identity_metadata": {},
        })
    }

    fn half_roster_row(issue_id: i32, number: &str, external_id: &str) -> Value {
        serde_json::json!({
            "issue_id": issue_id,
            "issue_number": number,
            "thread_id": null,
            "thread_title": null,
            "current_mapping_status": "unresolved",
            "provider": "comicvine",
            "external_id": external_id,
            "confidence": null,
            "_roster_only": true,
            "_provider_metadata": {"name": format!("Issue {number}"), "issue_number": number},
        })
    }

    fn regular_local_rows(count: i32) -> Vec<Value> {
        (1..=count)
            .map(|n| {
                serde_json::json!({
                    "issue_id": n,
                    "issue_number": n.to_string(),
                    "thread_id": 7,
                    "thread_title": "Half Volume",
                    "current_mapping_status": null,
                    "provider": null,
                    "external_id": null,
                    "confidence": null,
                    "_identity_metadata": {},
                })
            })
            .collect()
    }

    fn regular_roster_rows(count: i32) -> Vec<Value> {
        (1..=count)
            .map(|n| {
                serde_json::json!({
                    "issue_id": 1000 + n,
                    "issue_number": n.to_string(),
                    "thread_id": null,
                    "thread_title": null,
                    "current_mapping_status": "unresolved",
                    "provider": "comicvine",
                    "external_id": format!("ev{n}"),
                    "confidence": null,
                    "_roster_only": true,
                    "_provider_metadata": {"name": format!("Issue {n}"), "issue_number": n.to_string()},
                })
            })
            .collect()
    }

    /// #6342 acceptance: issues 1..=99 plus `1/2`, roster with unique regular
    /// issues and no half issue → 99 safe exact rows plus the unselected half
    /// row; the regular rows commit.
    #[test]
    fn queue_bootstrap_half_row_unselected_without_provider_half() {
        let mut local = regular_local_rows(99);
        local.push(half_local_row(100, "1/2"));
        let roster = regular_roster_rows(99);
        let mut counts = empty_counts();
        let plan = classify_queue_bootstrap_rows(&local, &roster, "comicvine", &mut counts);

        assert_eq!(counts["safe_exact_match"], 99);
        assert_eq!(
            plan.iter()
                .filter(|r| r["classification"] == "safe_exact_match")
                .count(),
            99
        );
        assert!(plan
            .iter()
            .filter(|r| r["classification"] == "safe_exact_match")
            .all(|r| r["default_selected"] == true));
        let half = plan
            .iter()
            .find(|r| r["issue_number"] == "1/2")
            .expect("half row present");
        assert_eq!(half["classification"], "unresolved");
        assert_eq!(half["default_selected"], false);
        assert_eq!(half["external_id"], Value::Null);
        assert_eq!(derive_scope_key(&plan, 1).as_deref(), Some("exact:1:1"));
    }

    /// #6342 acceptance: with a unique provider half issue the half row is
    /// proposed (safe_exact_match, default_selected) and commits.
    #[test]
    fn queue_bootstrap_unique_provider_half_is_proposed() {
        let mut local = regular_local_rows(99);
        local.push(half_local_row(100, "1/2"));
        let mut roster = regular_roster_rows(99);
        roster.push(half_roster_row(200, "1/2", "ev-half"));
        let mut counts = empty_counts();
        let plan = classify_queue_bootstrap_rows(&local, &roster, "comicvine", &mut counts);

        assert_eq!(counts["safe_exact_match"], 100);
        let half = plan
            .iter()
            .find(|r| r["issue_number"] == "1/2")
            .expect("half row present");
        assert_eq!(half["classification"], "safe_exact_match");
        assert_eq!(half["default_selected"], true);
        assert_eq!(half["external_id"], "ev-half");
    }

    /// #6342 acceptance: with two plausible half candidates the half row stays
    /// unselected and reviewable while the regular rows remain selectable and
    /// committable.
    #[test]
    fn queue_bootstrap_two_half_candidates_stay_reviewable() {
        let mut local = regular_local_rows(99);
        local.push(half_local_row(100, "1/2"));
        let mut roster = regular_roster_rows(99);
        roster.push(half_roster_row(200, "1/2", "ev-half-a"));
        roster.push(half_roster_row(201, "½", "ev-half-b"));
        let mut counts = empty_counts();
        let plan = classify_queue_bootstrap_rows(&local, &roster, "comicvine", &mut counts);

        assert_eq!(counts["safe_exact_match"], 99);
        assert_eq!(counts["needs_review_ambiguous"], 1);
        let half = plan
            .iter()
            .find(|r| r["issue_number"] == "1/2")
            .expect("half row present");
        assert_eq!(half["classification"], "needs_review_ambiguous");
        assert_eq!(half["default_selected"], false);
        // Regular rows are untouched and committable.
        assert_eq!(
            plan.iter()
                .filter(|r| r["classification"] == "safe_exact_match")
                .count(),
            99
        );
        assert!(plan
            .iter()
            .filter(|r| r["classification"] == "safe_exact_match")
            .all(|r| r["default_selected"] == true));
    }

