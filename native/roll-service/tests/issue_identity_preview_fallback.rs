//! Pure (no-database) unit tests for the CBL adoption preview resolver's
//! fallback helpers: series-title/number normalization, `cbl_series_group_id`
//! grouping keys, and the confirmed-series identity fallback added for #6419.
//!
//! These run without PostgreSQL; the HTTP-level behavior of the same resolver
//! is covered by `issue_identity.rs`.

// ---------------------------------------------------------------------------
// Unit tests for pure reconciliation functions (moved from issue_identity.rs).
// ---------------------------------------------------------------------------

mod unit {
    use comicpile_roll_service::issue_identity::{
        cbl_series_group_id, confirmed_series_fallback_batched, normalize_series_title_for_match,
        normalize_title_number, title_number_fallback_batched, AdoptionIdentityIndex,
        OwnedIssueFallbackIndex, OwnedIssueFallbackRow,
    };
    use serde_json::json;

    fn empty_identity_index() -> AdoptionIdentityIndex {
        AdoptionIdentityIndex::default()
    }

    fn row(
        id: i32,
        thread_id: i32,
        thread_title: &str,
        issue_number: &str,
    ) -> OwnedIssueFallbackRow {
        OwnedIssueFallbackRow {
            id,
            status: Some("unread".to_string()),
            read_at: None,
            thread_id,
            series_norm: normalize_series_title_for_match(thread_title),
            issue_norm: normalize_title_number(issue_number),
        }
    }

    fn make_entry(
        series_name: &str,
        volume_year: Option<i32>,
        publication_year: Option<i32>,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut entry = serde_json::Map::new();
        entry.insert("series_name".to_string(), json!(series_name.to_string()));
        if let Some(y) = volume_year {
            entry.insert("volume_year".to_string(), json!(y));
        }
        if let Some(y) = publication_year {
            entry.insert("publication_year".to_string(), json!(y));
        }
        entry
    }

    #[test]
    fn normalize_series_title_strips_trailing_four_digit_year() {
        assert_eq!(normalize_series_title_for_match("Nova (2007)"), "nova");
        assert_eq!(
            normalize_series_title_for_match("  Nova   (2007)  "),
            "nova"
        );
        // No year suffix: unchanged (aside from whitespace/lowercasing).
        assert_eq!(normalize_series_title_for_match("Nova"), "nova");
        // Parentheses that are not a four-digit year stay part of the title.
        assert_eq!(
            normalize_series_title_for_match("Batman (Rebirth)"),
            "batman (rebirth)"
        );
        assert_eq!(
            normalize_series_title_for_match("X-Men (2099 A.D.)"),
            "x-men (2099 a.d.)"
        );
        assert_eq!(
            normalize_series_title_for_match("Spider-Man (Vol. 2)"),
            "spider-man (vol. 2)"
        );
    }

    #[test]
    fn title_number_fallback_matches_yearless_cbl_entry_to_yeared_thread() {
        let index = OwnedIssueFallbackIndex {
            rows: vec![row(101, 10, "Nova (2007)", "1")],
        };
        let (resolved, canonical, reason, dup, _status, _read_at) =
            title_number_fallback_batched("Nova", "1", None, &index, &empty_identity_index());
        assert_eq!(resolved, Some(101));
        assert_eq!(canonical, Some(101));
        assert_eq!(reason, "resolved_via_title_number_fallback");
        assert!(!dup);
    }

    #[test]
    fn title_number_fallback_keeps_same_name_different_volumes_ambiguous() {
        let index = OwnedIssueFallbackIndex {
            rows: vec![
                row(101, 10, "Nova (2007)", "1"),
                row(202, 20, "Nova (2013)", "1"),
            ],
        };
        let (resolved, canonical, reason, dup, _status, _read_at) =
            title_number_fallback_batched("Nova", "1", None, &index, &empty_identity_index());
        assert_eq!(resolved, None);
        assert_eq!(canonical, None);
        assert_eq!(reason, "ambiguous_title_number_multiple_matches");
        assert!(!dup);
    }

    #[test]
    fn title_number_fallback_still_matches_exact_titles_without_year() {
        let index = OwnedIssueFallbackIndex {
            rows: vec![row(303, 30, "Saga", "1")],
        };
        let (resolved, canonical, reason, _dup, _status, _read_at) =
            title_number_fallback_batched("Saga", "1", None, &index, &empty_identity_index());
        assert_eq!(resolved, Some(303));
        assert_eq!(canonical, Some(303));
        assert_eq!(reason, "resolved_via_title_number_fallback");
    }

    #[test]
    fn series_group_id_strips_trailing_volume_year_from_name() {
        // Series name with trailing (YYYY) and volume_year set should group
        // identically to the same name without the year in the title.
        let entry_with_year = make_entry("Nova (2007)", Some(2007), None);
        let entry_without_year = make_entry("Nova", Some(2007), None);
        assert_eq!(
            cbl_series_group_id(&entry_with_year),
            cbl_series_group_id(&entry_without_year),
            "trailing volume year in series name should be stripped for grouping"
        );
    }

    #[test]
    fn series_group_id_different_years_different_groups() {
        // Same series name but different volume years should produce different groups.
        let entry_2007 = make_entry("Nova", Some(2007), None);
        let entry_2013 = make_entry("Nova", Some(2013), None);
        assert_ne!(
            cbl_series_group_id(&entry_2007),
            cbl_series_group_id(&entry_2013),
            "different volume years should produce different group IDs"
        );
    }

    #[test]
    fn series_group_id_no_year_in_name_no_volume_year() {
        // Series name without year and no volume year should produce a group ID.
        let entry = make_entry("Saga", None, None);
        let gid = cbl_series_group_id(&entry);
        assert!(!gid.is_empty(), "group ID must not be empty");
        assert!(
            gid.starts_with("source-series:"),
            "group ID must start with source-series:"
        );
    }

    #[test]
    fn series_group_id_without_year_in_name_with_volume_year() {
        // Series name without year but with volume year set should group.
        let entry = make_entry("Saga", Some(2019), None);
        let gid = cbl_series_group_id(&entry);
        assert!(!gid.is_empty(), "group ID must not be empty");
        assert!(
            gid.starts_with("source-series:"),
            "group ID must start with source-series:"
        );
    }

    #[test]
    fn series_group_id_parentheses_not_four_digit_year_kept() {
        // Parentheses that are not a four-digit year should stay part of the title
        // used for grouping (i.e., the group ID should be deterministic and different
        // from the version without those parentheses).
        let entry = make_entry("Batman (Rebirth)", None, None);
        let gid = cbl_series_group_id(&entry);
        // Group ID must not be empty and must have expected format.
        assert!(!gid.is_empty(), "group ID must not be empty");
        assert!(
            gid.starts_with("source-series:"),
            "group ID must start with source-series:"
        );
        // The group ID should be different from the plain "batman" group (no parentheses).
        let plain_gid = cbl_series_group_id(&make_entry("Batman", None, None));
        assert_ne!(
            gid, plain_gid,
            "group ID with parentheses must differ from without"
        );
    }

    #[test]
    fn series_group_id_whitespace_normalization() {
        // Whitespace should be collapsed.
        let entry1 = make_entry("  Nova   (2007)  ", Some(2007), None);
        let entry2 = make_entry("Nova (2007)", Some(2007), None);
        assert_eq!(
            cbl_series_group_id(&entry1),
            cbl_series_group_id(&entry2),
            "whitespace normalization must be consistent"
        );
    }

    #[test]
    fn series_group_id_publication_year_uses_publication_year() {
        // publication_year should be used when volume_year is not present.
        let entry = make_entry("Saga", None, Some(2020));
        let gid = cbl_series_group_id(&entry);
        assert!(!gid.is_empty(), "group ID must not be empty");
        assert!(
            gid.starts_with("source-series:"),
            "group ID must start with source-series:"
        );
    }

    #[test]
    fn series_group_id_distinct_volumes_without_explicit_year() {
        // When no volume_year/publication_year is present, the trailing year
        // in the series_name should still differentiate volumes.
        let entry_2007 = make_entry("Nova (2007)", None, None);
        let entry_2013 = make_entry("Nova (2013)", None, None);
        assert_ne!(
            cbl_series_group_id(&entry_2007),
            cbl_series_group_id(&entry_2013),
            "distinct trailing years in series_name should produce different group IDs even without explicit year fields"
        );
    }

    // --- Confirmed-series fallback tests (covers A3/A4 acceptance criteria) ---

    fn identity_index_with_confirmed_series(
        thread_ids: &[i32],
        series_id: &str,
    ) -> AdoptionIdentityIndex {
        let mut index = AdoptionIdentityIndex::default();
        for tid in thread_ids {
            index
                .confirmed_series_by_thread
                .entry(*tid)
                .or_default()
                .insert(series_id.to_string());
        }
        index
    }

    fn fallback_index_with_issues(issues: Vec<(i32, i32, &str)>) -> OwnedIssueFallbackIndex {
        // issues: (id, thread_id, issue_number)
        OwnedIssueFallbackIndex {
            rows: issues
                .into_iter()
                .map(|(id, thread_id, issue_number)| OwnedIssueFallbackRow {
                    id,
                    status: Some("unread".to_string()),
                    read_at: None,
                    thread_id,
                    series_norm: "unused".to_string(), // not used by confirmed_series_fallback
                    issue_norm: normalize_title_number(issue_number),
                })
                .collect(),
        }
    }

    #[test]
    fn confirmed_series_fallback_unique_match_resolves() {
        // A3: Preview entry whose issue number exists in exactly one thread
        // confirmed to the entry's ComicVine series resolves as existing with
        // that owned issue id, even when the thread title differs from the CBL
        // series name.
        let fallback_index = fallback_index_with_issues(vec![(101, 10, "1")]);
        let identity_index = identity_index_with_confirmed_series(&[10], "4050-123");

        let (resolved, canonical, reason, dup, _status, _read_at) =
            confirmed_series_fallback_batched("4050-123", "1", &fallback_index, &identity_index);
        assert_eq!(resolved, Some(101));
        assert_eq!(canonical, Some(101));
        assert_eq!(reason, "resolved_via_confirmed_series_fallback");
        assert!(!dup);
    }

    #[test]
    fn confirmed_series_fallback_zero_matches_stays_source_only() {
        // A4: Zero matches stay source-only (no owned issue for the series).
        let fallback_index = fallback_index_with_issues(vec![(101, 10, "1")]);
        let identity_index = identity_index_with_confirmed_series(&[10], "4050-123");

        // Entry has series_id "4050-999" which no thread is confirmed to.
        let (resolved, canonical, reason, _dup, _status, _read_at) =
            confirmed_series_fallback_batched("4050-999", "1", &fallback_index, &identity_index);
        assert_eq!(resolved, None);
        assert_eq!(canonical, None);
        assert_eq!(reason, "no_owned_issue_for_comicvine_id");
    }

    #[test]
    fn confirmed_series_fallback_multiple_matches_ambiguous() {
        // A4: Multiple matches stay ambiguous.
        let fallback_index = fallback_index_with_issues(vec![(101, 10, "1"), (202, 20, "1")]);
        let identity_index = identity_index_with_confirmed_series(&[10, 20], "4050-123");

        let (resolved, canonical, reason, _dup, _status, _read_at) =
            confirmed_series_fallback_batched("4050-123", "1", &fallback_index, &identity_index);
        assert_eq!(resolved, None);
        assert_eq!(canonical, None);
        assert_eq!(reason, "ambiguous_confirmed_series_multiple_matches");
    }

    #[test]
    fn confirmed_series_fallback_different_confirmed_issue_not_claimed() {
        // A4: A thread holding a different confirmed ComicVine issue at the same
        // number is never claimed.
        let fallback_index = fallback_index_with_issues(vec![(101, 10, "1")]);
        let mut identity_index = identity_index_with_confirmed_series(&[10], "4050-123");
        // Issue 101 is already confirmed to a DIFFERENT comicvine issue.
        identity_index
            .confirmed_cvids_by_issue
            .entry(101)
            .or_default()
            .insert("4000-999".to_string());

        let (resolved, canonical, reason, _dup, _status, _read_at) =
            confirmed_series_fallback_batched("4050-123", "1", &fallback_index, &identity_index);
        assert_eq!(resolved, None);
        assert_eq!(canonical, None);
        assert_eq!(reason, "no_owned_issue_for_comicvine_id");
    }

    #[test]
    fn confirmed_series_fallback_issue_with_no_confirmed_cvid_is_claimed() {
        // An issue with NO confirmed comicvine identity (empty set) should be
        // claimable by the series fallback.
        let fallback_index = fallback_index_with_issues(vec![(101, 10, "1")]);
        let mut identity_index = identity_index_with_confirmed_series(&[10], "4050-123");
        // Issue 101 has no confirmed cvids (empty set is treated as claimable).
        identity_index
            .confirmed_cvids_by_issue
            .entry(101)
            .or_default(); // inserts empty HashSet

        let (resolved, canonical, reason, _dup, _status, _read_at) =
            confirmed_series_fallback_batched("4050-123", "1", &fallback_index, &identity_index);
        assert_eq!(resolved, Some(101));
        assert_eq!(canonical, Some(101));
        assert_eq!(reason, "resolved_via_confirmed_series_fallback");
    }
}
