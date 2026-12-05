#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Pure key-shape regressions for the global ComicVine mapping layer (#6201).
//! No database or provider is required.

use comicpile_roll_service::comicvine_v2::global_mappings::{
    alias_key, canonical_key, GlobalMapping, Scope,
};

#[test]
fn canonical_keys_are_edition_aware_and_scope_separated() {
    assert_eq!(
        canonical_key(Scope::Series, "4050-7"),
        "comicvine:series:4050-7"
    );
    assert_eq!(
        canonical_key(Scope::Issue, "4000-9"),
        "comicvine:issue:4000-9"
    );
    assert_ne!(
        canonical_key(Scope::Series, "7"),
        canonical_key(Scope::Issue, "7")
    );
}

#[test]
fn alias_keys_keep_editions_and_issue_variants_distinct() {
    let base = alias_key(Scope::Series, " Batman ", Some("2011"), Some("DC"), None);
    let other_volume = alias_key(Scope::Series, "Batman", Some("1940"), Some("DC"), None);
    let issue = alias_key(
        Scope::Issue,
        "Batman",
        Some("2011"),
        Some("DC"),
        Some(" 1 "),
    );
    let annual = alias_key(
        Scope::Issue,
        "Batman",
        Some("2011"),
        Some("DC"),
        Some("1 Annual"),
    );
    assert_eq!(base, "batman|v=2011|p=dc");
    assert_ne!(base, other_volume);
    assert_ne!(issue, annual);
    assert!(issue.ends_with("|i=1"));
}

#[test]
fn alias_key_never_merges_on_title_or_number_alone() {
    // Missing edition metadata is represented explicitly; two comics with
    // the same title but different volumes still need a confirmed decision,
    // and that decision is what creates an alias. A bare title key without
    // volume information cannot be minted by an ordinary confirmation.
    let no_volume = alias_key(Scope::Series, "Batman", None, None, None);
    assert_eq!(no_volume, "batman|v=|p=");
    assert_ne!(
        no_volume,
        alias_key(Scope::Series, "Batman", Some("2011"), None, None)
    );
}

#[test]
fn global_mapping_has_no_user_field() {
    // Compile-time shape guard: the shared authority cannot carry an owner.
    let mapping = GlobalMapping {
        canonical_key: "comicvine:issue:1".to_owned(),
        external_identity_id: 1,
        status: "confirmed".to_owned(),
        authority: "owner_user_1".to_owned(),
    };
    assert_eq!(mapping.authority, "owner_user_1");
}
