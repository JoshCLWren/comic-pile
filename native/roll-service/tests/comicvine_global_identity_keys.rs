#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Unit tests for the global ComicVine canonical identity key derivation
//! (#6516, child of #6201). Pure logic: no database, no provider I/O.

use comicpile_roll_service::comicvine_global_identity as gi;

fn issue_key(publisher: Option<&str>, volume: &str, year: Option<i32>, number: &str) -> String {
    gi::issue_edition_key(publisher, volume, year, number).expect("identifiable issue edition key")
}

#[test]
fn identity_keys_follow_the_v12_v13_scheme() {
    // The V12/V13 SQL scheme is 'identity:' || provider || ':' || entity_type
    // || ':' || external_id; the Rust derivation must reproduce it exactly.
    assert_eq!(
        gi::identity_key("comicvine", "issue", "29319"),
        "identity:comicvine:issue:29319"
    );
    assert_eq!(
        gi::comicvine_issue_identity_key("29319"),
        "identity:comicvine:issue:29319"
    );
    assert_eq!(
        gi::comicvine_series_identity_key("75043"),
        "identity:comicvine:series:75043"
    );
    // The same numeric id is a different identity per entity type.
    assert_ne!(
        gi::comicvine_issue_identity_key("75043"),
        gi::comicvine_series_identity_key("75043")
    );
    assert_ne!(
        gi::identity_key("comicvine", "issue", "1"),
        gi::identity_key("otherdb", "issue", "1")
    );
}

#[test]
fn annuals_specials_suffixes_and_variants_stay_distinct() {
    let base = |number: &str| issue_key(Some("Marvel"), "Amazing Spider-Man", Some(1963), number);
    let one = base("1");
    // Annuals, specials, point-one variants, fractions and letter suffixes
    // are distinct identities, never the plain issue number.
    assert_ne!(one, base("Annual 1"));
    assert_ne!(one, base("annual #1"));
    assert_ne!(one, base("Special"));
    assert_ne!(one, base("Special 2"));
    assert_ne!(one, base("1.MU"));
    assert_ne!(one, base("1/2"));
    // Letter suffixes are text identities: "1A" is neither "1" nor "1B".
    assert_ne!(one, base("1A"));
    assert_ne!(base("1A"), base("1B"));
    // ...but their canonical form collapses case, so "1A" and "1a" agree.
    assert_eq!(base("1A"), base("1a"));
    assert_ne!(one, base("2"));
    assert_ne!(base("1"), base("10"));
    // Canonical equivalents share one identity.
    assert_eq!(one, base("1.0"));
    assert_eq!(one, base("01"));
    assert_eq!(base("1/2"), base("\u{00BD}"));
    assert_eq!(base("Annual 1"), base("annual #1"));
    assert_eq!(base("1.MU"), base("1.mu"));
    // A thousands-separated label collapses to its digit form, not to "1,000".
    assert_eq!(base("1,000"), base("1000"));
}

#[test]
fn distinct_volumes_and_publishers_stay_distinct() {
    // Same issue number in a different run of the same title: distinct.
    assert_ne!(
        issue_key(Some("Marvel"), "Amazing Spider-Man", Some(1963), "1"),
        issue_key(Some("Marvel"), "Amazing Spider-Man", Some(1999), "1")
    );
    // Same number in a different volume: distinct.
    assert_ne!(
        issue_key(Some("Marvel"), "Amazing Spider-Man", Some(1963), "1"),
        issue_key(Some("Marvel"), "Spectacular Spider-Man", Some(1976), "1")
    );
    // Same volume and number under a different publisher: distinct.
    assert_ne!(
        issue_key(Some("Marvel"), "Conan", Some(1970), "1"),
        issue_key(Some("Dark Horse"), "Conan", Some(1970), "1")
    );
    // Unknown publisher never merges with a named one.
    assert_ne!(
        issue_key(None, "Conan", Some(1970), "1"),
        issue_key(Some("Marvel"), "Conan", Some(1970), "1")
    );
    // Publisher spelling/casing normalizes.
    assert_eq!(
        issue_key(Some("  Marvel "), "Conan", Some(1970), "1"),
        issue_key(Some("marvel"), "Conan", Some(1970), "1")
    );
}

#[test]
fn keys_never_merge_by_title_or_number_alone() {
    let series = gi::series_edition_key(Some("Marvel"), "Amazing Spider-Man", Some(1963))
        .expect("series edition key");
    let issue = issue_key(Some("Marvel"), "Amazing Spider-Man", Some(1963), "1");
    // A series edition key is not an issue key and vice versa.
    assert!(series.starts_with(gi::SERIES_EDITION_PREFIX));
    assert!(issue.starts_with(gi::ISSUE_EDITION_PREFIX));
    assert_ne!(series, issue);
    // The issue key carries all three components, not the number alone.
    assert!(issue.ends_with(":1"));
    assert!(issue.contains("amazing spider man"));
    assert!(issue.contains("marvel"));
    // The same issue number under two titles is not the same comic.
    assert_ne!(
        issue_key(Some("Marvel"), "Amazing Spider-Man", Some(1963), "5"),
        issue_key(Some("Marvel"), "Uncanny X-Men", Some(1963), "5")
    );
}

#[test]
fn empty_identity_components_yield_no_key() {
    // An empty issue label never matches anything, not even another empty one.
    assert_eq!(
        gi::issue_edition_key(Some("Marvel"), "Conan", Some(1970), ""),
        None
    );
    assert_eq!(
        gi::issue_edition_key(Some("Marvel"), "Conan", Some(1970), "  "),
        None
    );
    assert_eq!(
        gi::issue_edition_key(Some("Marvel"), "Conan", Some(1970), "#"),
        None
    );
    // An empty volume name yields no series or issue key.
    assert_eq!(gi::series_edition_key(Some("Marvel"), "", None), None);
    assert_eq!(
        gi::issue_edition_key(Some("Marvel"), "   ", Some(1970), "1"),
        None
    );
}

#[test]
fn volume_run_key_combines_name_and_year() {
    // A trailing " (YYYY)" in the name and an explicit start_year agree.
    assert_eq!(
        gi::volume_run_key("Superman (2023)", None),
        gi::volume_run_key("Superman", Some(2023))
    );
    assert_eq!(
        gi::volume_run_key("Superman", Some(2023)),
        "superman::y2023"
    );
    // Without any year the name alone is the run key.
    assert_eq!(gi::volume_run_key("  Superman  ", None), "superman");
    // Different years are different runs.
    assert_ne!(
        gi::volume_run_key("Superman", Some(2023)),
        gi::volume_run_key("Superman", Some(1986))
    );
    // Whitespace collapses.
    assert_eq!(
        gi::volume_run_key("Amazing   Spider-Man", None),
        gi::volume_run_key("amazing spider-man", None)
    );
}

#[test]
fn series_edition_keys_are_edition_aware() {
    let asm_1963 = gi::series_edition_key(Some("Marvel"), "Amazing Spider-Man", Some(1963))
        .expect("series key");
    assert_eq!(asm_1963, "series-edition:marvel:amazing spider man::y1963");
    // Distinct runs and publishers stay distinct.
    assert_ne!(
        asm_1963,
        gi::series_edition_key(Some("Marvel"), "Amazing Spider-Man", Some(1999)).unwrap()
    );
    assert_ne!(
        asm_1963,
        gi::series_edition_key(Some("DC"), "Amazing Spider-Man", Some(1963)).unwrap()
    );
    assert_ne!(
        asm_1963,
        gi::series_edition_key(Some("Marvel"), "Amazing Spider-Man Vol. 2", Some(1999)).unwrap()
    );
}

#[test]
fn mapping_statuses_match_the_schema_check_constraint() {
    assert_eq!(
        gi::MAPPING_STATUSES,
        [
            "unresolved",
            "candidate",
            "confirmed",
            "rejected",
            "deferred"
        ]
    );
}
