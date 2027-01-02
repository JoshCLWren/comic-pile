//! Which confirmed ComicVine issue mapping speaks for an issue (#6521).
//!
//! An issue can hold more than one confirmed mapping. Every view must elect
//! the same one, or its cover can come from one edition while its detail,
//! credits, search text and store date come from another. The rule is the one
//! library search, issue detail and reading snapshots use: highest confidence
//! first, then the lowest identity id.

/// `ORDER BY` terms for the mapping alias `mapping`.
pub(crate) fn order_by(mapping: &str) -> String {
    format!("{mapping}.confidence DESC NULLS LAST, {mapping}.external_identity_id")
}
