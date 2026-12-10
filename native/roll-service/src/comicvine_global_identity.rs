//! Global ComicVine canonical identity keys (#6516, child of #6201).
//!
//! The V14 migration creates the global mapping layer
//! (`global_comicvine_series_mappings`, `global_comicvine_issue_mappings`,
//! `global_comicvine_mapping_conflicts`) independently of any user's
//! thread/issue rows. Each mapping is keyed by an edition-aware canonical
//! identity — publisher, volume/run and issue number, including annuals,
//! specials, suffixes and variants — and points at the existing global
//! `external_identities` row through the V12/V13 identity key scheme
//! (`identity:<provider>:<entity_type>:<external_id>`).
//!
//! The derivations here are pure functions so the migration backfill (a later
//! child), the write paths and the unit tests all share one definition. The
//! edition keys never merge comics by title or issue number alone: an issue
//! key always carries publisher + volume/run + canonical issue label, and an
//! unidentifiable (empty) volume or issue label yields no key at all instead of
//! collapsing distinct comics onto one edition.

use crate::comicvine_matching::{normalize_issue_label, normalize_title};

/// Provider namespace shared with `external_identities.provider`.
pub const COMICVINE_PROVIDER: &str = "comicvine";
/// Entity type for ComicVine volumes, shared with `external_identities.entity_type`.
pub const SERIES_ENTITY_TYPE: &str = "series";
/// Entity type for ComicVine issues, shared with `external_identities.entity_type`.
pub const ISSUE_ENTITY_TYPE: &str = "issue";

/// Key prefix of a series edition key.
pub const SERIES_EDITION_PREFIX: &str = "series-edition:";
/// Key prefix of an issue edition key.
pub const ISSUE_EDITION_PREFIX: &str = "issue-edition:";

/// Mapping statuses shared with the `status` CHECK constraints of the V14
/// mapping tables (and with the per-user mapping tables).
pub const MAPPING_STATUSES: [&str; 5] = [
    "unresolved",
    "candidate",
    "confirmed",
    "rejected",
    "deferred",
];

/// Canonical comic identity key in the V12/V13 scheme:
/// `identity:<provider>:<entity_type>:<external_id>`.
pub fn identity_key(provider: &str, entity_type: &str, external_id: &str) -> String {
    format!("identity:{provider}:{entity_type}:{external_id}")
}

/// Identity key of the `external_identities` row for a ComicVine volume.
pub fn comicvine_series_identity_key(external_id: &str) -> String {
    identity_key(COMICVINE_PROVIDER, SERIES_ENTITY_TYPE, external_id)
}

/// Identity key of the `external_identities` row for a ComicVine issue.
pub fn comicvine_issue_identity_key(external_id: &str) -> String {
    identity_key(COMICVINE_PROVIDER, ISSUE_ENTITY_TYPE, external_id)
}

/// Publisher component of an edition key: the canonical title slug, or an
/// empty component when the publisher is unknown. An empty publisher never
/// merges two comics by itself; the volume/run and issue number components
/// still have to agree.
pub fn publisher_key(publisher: Option<&str>) -> String {
    publisher.map_or_else(String::new, normalize_title)
}

/// Split a trailing ` (YYYY)` run year off a volume name, returning the
/// collapsed base name and the embedded year, if any.
fn split_trailing_year(value: &str) -> (String, Option<i32>) {
    let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(inner) = collapsed.strip_suffix(')') {
        if let Some(open) = inner.rfind('(') {
            let year = &inner[open + 1..];
            if year.len() == 4
                && year.bytes().all(|b| b.is_ascii_digit())
                && inner[..open].ends_with(' ')
            {
                return (
                    inner[..open].trim_end().to_string(),
                    year.parse::<i32>().ok(),
                );
            }
        }
    }
    (collapsed, None)
}

/// Volume/run component of an edition key: the normalized volume name plus
/// the run year, taken from `start_year` when known and otherwise from a
/// trailing ` (YYYY)` in the name. Distinct runs of the same title (different
/// years) and distinct volumes stay distinct. Returns an empty component when
/// the volume name carries no identity.
pub fn volume_run_key(volume_name: &str, start_year: Option<i32>) -> String {
    let (base, embedded_year) = split_trailing_year(volume_name);
    let base = normalize_title(&base);
    if base.is_empty() {
        return String::new();
    }
    match start_year.or(embedded_year) {
        Some(year) => format!("{base}::y{year}"),
        None => base,
    }
}

/// Canonical issue-label component of an edition key. Reuses the shared
/// ComicVine label normalizer, so `Annual 1`, `Special`, `1.MU` and `1/2` are
/// four distinct identities and never collapse into the plain `1`; `½` and
/// `1/2` share one identity. An empty label yields an empty component, which
/// makes the issue edition key unidentifiable rather than mergeable.
pub fn issue_number_key(issue_number: &str) -> String {
    normalize_issue_label(issue_number).canonical
}

/// Edition-aware canonical series identity: publisher + volume/run. Returns
/// `None` when the volume name carries no identity, because a series is never
/// keyed by publisher or title fragments alone.
pub fn series_edition_key(
    publisher: Option<&str>,
    volume_name: &str,
    start_year: Option<i32>,
) -> Option<String> {
    let volume = volume_run_key(volume_name, start_year);
    if volume.is_empty() {
        return None;
    }
    Some(format!(
        "{SERIES_EDITION_PREFIX}{}:{}",
        publisher_key(publisher),
        volume
    ))
}

/// Edition-aware canonical issue identity: publisher + volume/run + issue
/// number. Returns `None` when the volume or the issue label carries no
/// identity, so comics are never merged by title or number alone.
pub fn issue_edition_key(
    publisher: Option<&str>,
    volume_name: &str,
    start_year: Option<i32>,
    issue_number: &str,
) -> Option<String> {
    let volume = volume_run_key(volume_name, start_year);
    let number = issue_number_key(issue_number);
    if volume.is_empty() || number.is_empty() {
        return None;
    }
    Some(format!(
        "{ISSUE_EDITION_PREFIX}{}:{}:{}",
        publisher_key(publisher),
        volume,
        number
    ))
}

/// Compose a series edition key from canonical components already stored on a
/// global series mapping (`publisher_key`, `volume_key`). Manual writers use
/// this when a thread references a canonical series but the provider metadata
/// is not hydrated yet, so the derived key still matches the V15/V16 backfill.
pub fn series_edition_key_from_parts(publisher_key: &str, volume_key: &str) -> Option<String> {
    if volume_key.is_empty() {
        return None;
    }
    Some(format!(
        "{SERIES_EDITION_PREFIX}{publisher_key}:{volume_key}"
    ))
}

/// Compose an issue edition key from canonical components already stored on a
/// global series mapping plus an issue label.
pub fn issue_edition_key_from_parts(
    publisher_key: &str,
    volume_key: &str,
    issue_number: &str,
) -> Option<String> {
    let number = issue_number_key(issue_number);
    if volume_key.is_empty() || number.is_empty() {
        return None;
    }
    Some(format!(
        "{ISSUE_EDITION_PREFIX}{publisher_key}:{volume_key}:{number}"
    ))
}
