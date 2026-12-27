//! Numeric ComicVine ids for test fixtures (#7878).
//!
//! The import trigger fills the typed `comicvine_issues` and
//! `comicvine_volumes` rows only for a numeric `external_id`, as in
//! production. A fixture that names its identity with a text label uses this
//! helper, so the typed row exists and the reads under test see it.

/// A stable numeric ComicVine id for a fixture label. The same label always
/// gives the same id, so a later lookup by label still finds the identity.
pub fn comicvine_fixture_id(label: &str) -> String {
    let hash = label.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    (hash % 1_000_000_000_000).to_string()
}
