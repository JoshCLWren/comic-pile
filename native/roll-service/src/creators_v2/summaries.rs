//! Bounded aggregation for `GET /api/v2/creators/summaries` (#8356).
//!
//! The endpoint used to hydrate the reader's whole candidate-thread library in
//! Rust (`load_library`) and transfer every issue, credit and rating row back
//! over the wire just to return a few per-key statistics: two production
//! requests in the #8090 sample read ~2.74 MB each, 27x the R8 budget. This
//! module reads only the evidence that the requested keys need.
//!
//! Every statement below is set-based, owner-scoped and index-driven (#7614
//! R9). Their results are bounded by the requested keys, so the same key set
//! reads the same rows no matter how large the rest of the library is. The
//! semantics mirror `load_library` plus `build_summaries` exactly:
//!
//! - credits come from the reader's own confirmed ComicVine person credits and
//!   from the thread's manual credits, with manual credits used only for an
//!   issue that has no provider credit at all (`load_library`'s fallback);
//! - a comic that appears twice under one confirmed ComicVine identity is
//!   folded onto its canonical row (`creators_v2_identity`), including the
//!   read state of every copy and one rating per comic;
//! - a rating contributes to the average only from a headline-role credit;
//! - `read_unrated_count` and `upcoming_count` are one row per attributed
//!   comic, and a rated comic is reported by the rating collections only.

use super::*;

/// One row per distributed statement is a small fixed decode target; see
/// `SummaryQuery` for the shapes.
///
/// Requested creator ids, both as the whole array and as `ANY(...)` members,
/// are the only parameters. `$1` is the requested creator ids, `$2` the reader
/// id.
///
/// `credited` starts from the *reader's* confirmed issue identities (owner
/// scoped, so it never walks another reader's library), keeps only those that
/// credit one of the requested people, and folds each copy onto its identity
/// group's canonical issue. The group election is `MIN(id)` over every live
/// owned issue in that group, which is what `creators_v2_identity::load_dedupe`
/// elects; `live` is therefore read for the reader only.
pub(super) const CREDITED_ISSUES: &str = "WITH live AS MATERIALIZED (
        SELECT i.id::bigint AS id, i.status, i.thread_id::bigint AS thread_id
        FROM threads t JOIN issues i ON i.thread_id = t.id
        WHERE t.user_id = $2 AND i.merged_into_issue_id IS NULL),
    identity_evidence AS (
        SELECT m.issue_id::bigint AS issue_id,
               m.external_identity_id::bigint AS identity_id
        FROM issue_external_identity_mappings m
        JOIN external_identities e ON e.id = m.external_identity_id
        JOIN live l ON l.id = m.issue_id
        WHERE m.status = 'confirmed' AND e.provider = 'comicvine'
              AND e.entity_type = 'issue'
        UNION ALL
        SELECT l.id, ci.canonical_external_identity_id::bigint
        FROM live l
        JOIN catalog_issues ci ON ci.id = l.catalog_issue_id
        JOIN external_identities e ON e.id = ci.canonical_external_identity_id
        WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'),
    grouped AS (
        SELECT l.id, l.thread_id,
               COALESCE(i.identity_id, -l.id) AS grp
        FROM live l LEFT JOIN identity_evidence i ON i.issue_id = l.id),
    canonical AS (
        SELECT grp, MIN(id) AS canonical_id FROM grouped GROUP BY grp),
    issue_group AS (
        SELECT g.id AS issue_id, c.canonical_id
        FROM grouped g JOIN canonical c ON c.grp = g.grp),
    group_read AS (
        SELECT c.canonical_id, bool_or(l.status = 'read') AS is_read
        FROM canonical c
        JOIN grouped g ON g.grp = c.grp
        JOIN live l ON l.id = g.id
        GROUP BY c.canonical_id),
    wanted_identities AS (
        SELECT DISTINCT m.external_identity_id
        FROM comicvine_issue_entities ce
        JOIN issue_external_identity_mappings m
          ON m.external_identity_id = ce.issue_external_identity_id
        WHERE ce.kind = 'person' AND ce.comicvine_id = ANY($1::bigint[])
              AND m.status = 'confirmed'),
    credited AS (
        SELECT DISTINCT m.issue_id::bigint AS issue_id
        FROM issue_external_identity_mappings m
        JOIN live l ON l.id = m.issue_id
        WHERE m.external_identity_id IN (SELECT external_identity_id FROM wanted_identities)
              AND m.status = 'confirmed')
    SELECT ic.canonical_id, g.thread_id, gr.is_read
    FROM credited c
    JOIN issue_group ic ON ic.issue_id = c.issue_id
    JOIN grouped g ON g.id = ic.canonical_id
    JOIN group_read gr ON gr.canonical_id = ic.canonical_id";

/// The reader's manual credits, for the requested names only.
pub(super) const MANUAL_CREDITS: &str = "SELECT mc.thread_id::bigint, mc.name, mc.role
     FROM thread_manual_credits mc
     JOIN threads t ON t.id = mc.thread_id
     WHERE t.user_id = $1
     ORDER BY mc.thread_id, mc.\"position\"";

/// Provider person credits for the requested people on the attributed issues.
pub(super) const PROVIDER_CREDITS: &str = "SELECT ce.comicvine_id, entity.name, ce.role
     FROM comicvine_issue_entities ce
     JOIN comicvine_entities entity USING (kind, comicvine_id)
     WHERE ce.kind = 'person' AND ce.comicvine_id = ANY($1::bigint[])";

/// Credits for the requested people on an explicit issue set. Kept separate
/// from the credited-issue walk so one statement answers "which roles and
/// names does each requested person carry here".
pub(super) const ISSUE_CREDITS: &str = "SELECT ce.comicvine_id, entity.name, ce.role
     FROM issue_external_identity_mappings m
     JOIN comicvine_issue_entities ce
       ON ce.issue_external_identity_id = m.external_identity_id
     JOIN comicvine_entities entity USING (kind, comicvine_id)
     WHERE m.status = 'confirmed' AND ce.kind = 'person'
           AND ce.comicvine_id = ANY($1::bigint[])
           AND m.issue_id = ANY($2::integer[])";

/// One latest effective rating per canonical attributed comic. The canonical
/// copy's own rating wins, then the lowest issue id, matching the fold in
/// `creators_v2_identity::apply`.
pub(super) const ISSUE_RATINGS: &str = "SELECT DISTINCT ON (ic.canonical_id) ic.canonical_id, ev.rating
     FROM events ev
     JOIN issues i ON i.id = ev.issue_id
     JOIN issue_external_identity_mappings m ON m.issue_id = ev.issue_id
     JOIN external_identities e ON e.id = m.external_identity_id
     WHERE ev.user_id = $1 AND ev.type = 'rate' AND ev.rating IS NOT NULL
           AND ev.undone_by_snapshot_id IS NULL
           AND m.status = 'confirmed' AND e.provider = 'comicvine'
           AND i.merged_into_issue_id IS NULL
     ORDER BY ic.canonical_id, (i.id <> ic.canonical_id), i.id, ev.timestamp DESC, ev.id DESC";

/// One attributed comic of a requested creator: the canonical issue, its
/// folded read state, the creator's display name and every role credited to
/// the creator there.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct AttributedIssue {
    pub(super) canonical_issue_id: i64,
    pub(super) thread_id: i64,
    pub(super) is_read: bool,
    pub(super) creator_id: i64,
    pub(super) display_name: String,
    pub(super) roles: BTreeSet<String>,
}

/// Per-key statistics assembled from the bounded reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct KeyStatistics {
    pub(super) display_name: String,
    pub(super) roles: BTreeSet<String>,
    /// One rating per rated attributed comic whose credit is a headline role.
    pub(super) headline_ratings: Vec<f64>,
    /// Attributed comics that are read and have no effective rating.
    pub(super) read_unrated: BTreeSet<i64>,
    /// Attributed comics that are unread and have no effective rating.
    pub(super) upcoming: BTreeSet<i64>,
}

impl KeyStatistics {
    pub(super) fn item(&self, creator_key: &str) -> CreatorSummaryItem {
        CreatorSummaryItem {
            canonical_creator_key: creator_key.to_string(),
            display_name: self.display_name.clone(),
            normalized_roles: self.roles.iter().cloned().collect(),
            average_rating: (!self.headline_ratings.is_empty())
                .then(|| round2(mean(&self.headline_ratings))),
            ratings_count: self.headline_ratings.len() as i64,
            read_unrated_count: self.read_unrated.len() as i64,
            upcoming_count: self.upcoming.len() as i64,
        }
    }
}

/// The requested people do not appear in the reader's library. The response
/// omits their keys entirely, exactly as the full-library path did.
pub(super) fn is_unknown(&self) -> bool {
    self.read_unrated.is_empty() && self.upcoming.is_empty() && self.headline_ratings.is_empty()
        && self.roles.is_empty()
}

/// Accumulate one attributed comic for a creator.
pub(super) fn attribute(
    statistics: &mut KeyStatistics,
    issue_id: i64,
    is_read: bool,
    rating: Option<f64>,
    display_name: &str,
    roles: &BTreeSet<String>,
) {
    if statistics.display_name.is_empty() {
        statistics.display_name = display_name.to_string();
    }
    statistics.roles.extend(roles.iter().cloned());
    match rating {
        Some(value) => {
            if roles
                .iter()
                .any(|role| HEADLINE_ROLES.contains(&role.as_str()))
            {
                statistics.headline_ratings.push(value);
            }
        }
        None if is_read => {
            statistics.read_unrated.insert(issue_id);
        }
        None => {
            statistics.upcoming.insert(issue_id);
        }
    }
}
