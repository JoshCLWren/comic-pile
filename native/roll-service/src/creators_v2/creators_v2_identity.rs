//! Identity-level deduplication for `/api/v2/creators*` (#6241).
//!
//! Unmerged duplicate threads can hold the same comic twice: both rows carry a
//! confirmed mapping to one ComicVine issue, or one carries the shared catalog
//! link (`issues.catalog_issue_id`) to that same issue identity. Creator
//! analytics used to project both rows, so a single comic counted twice in
//! rated/read-unrated totals and in a creator's own issue list. Reconciliation
//! merges (#3580 / #6220) already suppress `merged_into_issue_id` rows; this
//! module extends the same rule to live copies that merely share a provider
//! identity.
//!
//! The canonical copy is the oldest live owned issue in the identity group.
//! Evidence (credits, ratings, read state, metadata) from the suppressed copies
//! is folded onto that canonical issue instead of being discarded, so no
//! creator credit or saved rating is lost, a comic read in any copy is not
//! reported upcoming, and every denominator sees exactly one row per comic.
//! Nothing about the reader's library rows, threads, mappings or history is
//! changed.

use super::{
    creator_credits::{CV_CREDIT_ARRAYS, CV_METADATA_FOR_IDENTITY},
    query_error, CreatorCredit, CreatorSummaryCoverage,
    OwnedIssue, CV_CREDIT_VALID, MANUAL_CREDIT_VALID,
};
use crate::ApiError;
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub(crate) struct IdentityDedupe {
    /// Every live owned issue in the requested scope maps to its group's
    /// canonical issue id. Unmapped issues map to themselves.
    pub(crate) canonical_by_issue: HashMap<i64, i64>,
    /// Non-canonical issue ids, shared with the read-without-rating audit so a
    /// suppressed twin is not reported as an edition conflict of its own comic.
    pub(crate) suppressed: Vec<i64>,
}

impl IdentityDedupe {
    fn canonical(&self, issue_id: i64) -> i64 {
        self.canonical_by_issue
            .get(&issue_id)
            .copied()
            .unwrap_or(issue_id)
    }
}

/// Elect one canonical issue per confirmed ComicVine identity among the live
/// owned issues in scope. An issue joins its group through either a confirmed
/// direct mapping or the shared catalog link (`issues.catalog_issue_id` ->
/// `catalog_issues.canonical_external_identity_id`). `$2` narrows the
/// population to the issues already loaded by `load_library`; passing NULL
/// elects across the whole library. `MIN(identity_id)` picks one provider
/// identity when a row has more than one; `external_identities` is unique on
/// `(provider, entity_type, external_id)`, so the id is the provider identity.
pub(crate) async fn load_dedupe<C>(
    connection: &C,
    user_id: i32,
    issue_filter: Option<&[i64]>,
) -> Result<IdentityDedupe, ApiError>
where
    C: tokio_postgres::GenericClient + Sync,
{
    let sql = "WITH live AS (
                   SELECT i.id::bigint AS id
                   FROM issues i JOIN threads t ON t.id = i.thread_id
                   WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
                         AND ($2::bigint[] IS NULL OR i.id::bigint = ANY($2::bigint[]))),
               identity_evidence AS (
                   SELECT m.issue_id::bigint AS issue_id,
                          m.external_identity_id::bigint AS identity_id
                   FROM issue_external_identity_mappings m
                   JOIN external_identities e ON e.id = m.external_identity_id
                   JOIN live l ON l.id = m.issue_id::bigint
                   WHERE m.status = 'confirmed' AND e.provider = 'comicvine'
                         AND e.entity_type = 'issue'
                   UNION ALL
                   -- #7630: the shared catalog is the same ComicVine issue
                   -- evidence as a direct mapping. A release-adopted copy may
                   -- carry only issues.catalog_issue_id, so grouping on direct
                   -- mappings alone listed one comic twice.
                   SELECT i.id::bigint, ci.canonical_external_identity_id::bigint
                   FROM issues i
                   JOIN live l ON l.id = i.id::bigint
                   JOIN catalog_issues ci ON ci.id = i.catalog_issue_id
                   JOIN external_identities e ON e.id = ci.canonical_external_identity_id
                   WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'),
               identity AS (
                   SELECT issue_id, MIN(identity_id) AS identity_id
                   FROM identity_evidence
                   GROUP BY issue_id),
               groups AS (
                   SELECT l.id, COALESCE(i.identity_id, -l.id) AS grp
                   FROM live l LEFT JOIN identity i ON i.issue_id = l.id),
               canonical AS (
                   SELECT grp, MIN(id) AS canonical_id FROM groups GROUP BY grp)
               SELECT g.id, c.canonical_id
               FROM groups g JOIN canonical c ON c.grp = g.grp";
    let rows = connection
        .query(sql, &[&user_id, &issue_filter])
        .await
        .map_err(query_error)?;
    let mut canonical_by_issue = HashMap::new();
    let mut suppressed = Vec::new();
    for row in rows {
        let issue_id: i64 = row.get(0);
        let canonical_id: i64 = row.get(1);
        if issue_id != canonical_id {
            suppressed.push(issue_id);
        }
        canonical_by_issue.insert(issue_id, canonical_id);
    }
    suppressed.sort_unstable();
    Ok(IdentityDedupe {
        canonical_by_issue,
        suppressed,
    })
}

/// Fold every suppressed copy's evidence onto its canonical issue and drop the
/// duplicate rows from the in-memory library snapshot. This is the only place
/// the library changes; the database keeps all reader rows untouched.
pub(crate) fn apply(
    dedupe: &IdentityDedupe,
    issues: &mut Vec<OwnedIssue>,
    issue_index: &mut HashMap<i64, usize>,
    credits: &mut HashMap<i64, Vec<CreatorCredit>>,
    ratings: &mut HashMap<i64, f64>,
    rating_timestamps: &mut HashMap<i64, DateTime<Utc>>,
    metadata_issues: &mut HashSet<i64>,
) {
    // Read state is per comic, not per row: a duplicate copy can be the one
    // marked read. Fold it before dropping suppressed rows so the surviving
    // canonical issue is not misreported as unread (and listed as upcoming).
    let mut group_read: HashMap<i64, bool> = HashMap::new();
    for issue in issues.iter() {
        let read = issue.status == "read";
        group_read
            .entry(dedupe.canonical(issue.id))
            .and_modify(|value| *value |= read)
            .or_insert(read);
    }
    issues.retain(|issue| dedupe.canonical(issue.id) == issue.id);
    for issue in issues.iter_mut() {
        if group_read
            .get(&dedupe.canonical(issue.id))
            .copied()
            .unwrap_or(false)
        {
            issue.status = "read".to_string();
        }
    }
    *issue_index = issues
        .iter()
        .enumerate()
        .map(|(index, issue)| (issue.id, index))
        .collect();

    let mut folded_credits: HashMap<i64, Vec<CreatorCredit>> = HashMap::new();
    for (issue_id, values) in credits.drain() {
        folded_credits
            .entry(dedupe.canonical(issue_id))
            .or_default()
            .extend(values);
    }
    for values in folded_credits.values_mut() {
        values.sort_by(|a, b| {
            a.external_id
                .cmp(&b.external_id)
                .then(a.roles.cmp(&b.roles))
                .then(a.display_name.cmp(&b.display_name))
        });
        values.dedup_by(|a, b| a.external_id == b.external_id && a.roles == b.roles);
    }
    *credits = folded_credits;

    // Canonical evidence wins on conflict; then the oldest rating wins. Sorting
    // before `or_insert` makes the merge deterministic across HashMap iteration.
    let mut sources: Vec<(i64, f64)> = ratings.drain().collect();
    sources.sort_by_key(|(id, _)| (dedupe.canonical(*id) != *id, *id));
    let mut folded_ratings = HashMap::new();
    for (issue_id, rating) in sources {
        folded_ratings
            .entry(dedupe.canonical(issue_id))
            .or_insert(rating);
    }
    *ratings = folded_ratings;

    let mut sources: Vec<(i64, DateTime<Utc>)> = rating_timestamps.drain().collect();
    sources.sort_by_key(|(id, _)| (dedupe.canonical(*id) != *id, *id));
    let mut folded_timestamps = HashMap::new();
    for (issue_id, timestamp) in sources {
        folded_timestamps
            .entry(dedupe.canonical(issue_id))
            .or_insert(timestamp);
    }
    *rating_timestamps = folded_timestamps;

    *metadata_issues = metadata_issues
        .iter()
        .map(|issue_id| dedupe.canonical(*issue_id))
        .collect();
}

/// Library-wide coverage totals used as scoped-request denominators. Rating,
/// ComicVine-credit and manual-credit evidence is collected per identity group
/// before the canonical row is counted, so a duplicated comic contributes one
/// issue with the union of its copies' evidence. This mirrors `apply` exactly.
pub(crate) async fn load_coverage(
    connection: &deadpool_postgres::Object,
    user_id: i32,
) -> Result<CreatorSummaryCoverage, ApiError> {
    let sql = format!(
        "WITH live AS (
              SELECT i.id::bigint AS id, i.status,
                     t.manual_creator_credits::jsonb AS manual,
                     i.catalog_issue_id::bigint AS catalog_issue_id
              FROM issues i JOIN threads t ON t.id = i.thread_id
              WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL),
          identity_evidence AS (
              SELECT m.issue_id::bigint AS issue_id,
                     m.external_identity_id::bigint AS identity_id
              FROM issue_external_identity_mappings m
              JOIN external_identities e ON e.id = m.external_identity_id
              WHERE m.status = 'confirmed' AND e.provider = 'comicvine'
                    AND e.entity_type = 'issue'
                    AND m.issue_id IN (SELECT id::integer FROM live)
              UNION ALL
              -- #7630: catalog-linked copies are the same ComicVine issue as
              -- directly mapped copies, so coverage counts the group once.
              SELECT l.id, ci.canonical_external_identity_id::bigint
              FROM live l
              JOIN catalog_issues ci ON ci.id = l.catalog_issue_id
              JOIN external_identities e ON e.id = ci.canonical_external_identity_id
              WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'),
          identity AS (
              SELECT issue_id, MIN(identity_id) AS identity_id
              FROM identity_evidence
              GROUP BY issue_id),
          groups AS (
              SELECT l.id, l.status, l.manual, COALESCE(i.identity_id, -l.id) AS grp
              FROM live l LEFT JOIN identity i ON i.issue_id = l.id),
          canonical AS (
              SELECT grp, MIN(id) AS canonical_id FROM groups GROUP BY grp),
          deduped AS (
              SELECT g.* FROM groups g JOIN canonical c
                ON c.grp = g.grp AND c.canonical_id = g.id),
          -- Mirrors `apply`: read state is folded across the identity group.
          group_read AS (
              SELECT grp, bool_or(status = 'read') AS is_read FROM groups GROUP BY grp),
          rated_groups AS (
              SELECT DISTINCT g.grp
              FROM events ev JOIN groups g ON g.id = ev.issue_id
              WHERE ev.type = 'rate' AND ev.rating IS NOT NULL
                    AND ev.context->>'undone_by_snapshot_id' IS NULL),
          -- #7579: the reader's own confirmed identities first, so credit
          -- parsing never touches another reader's mappings.
          reader_identities AS MATERIALIZED (
              SELECT DISTINCT g.grp, m.external_identity_id
              FROM groups g
              JOIN issue_external_identity_mappings m ON m.issue_id = g.id::integer
              WHERE m.status = 'confirmed'),
          cv_groups AS (
              SELECT DISTINCT r.grp
              FROM reader_identities r
              {CV_METADATA_FOR_IDENTITY}
              WHERE EXISTS (
                  SELECT 1 FROM jsonb_array_elements({CV_CREDIT_ARRAYS}) c
                  WHERE {CV_CREDIT_VALID})),
          manual_groups AS (
              SELECT DISTINCT g.grp FROM groups g
              WHERE EXISTS (
                  SELECT 1 FROM jsonb_array_elements(
                      CASE WHEN jsonb_typeof(g.manual) = 'array'
                           THEN g.manual ELSE '[]'::jsonb END) c
                  WHERE {MANUAL_CREDIT_VALID})),
          classified AS (
              SELECT CASE WHEN gr.is_read THEN 'read' ELSE d.status END AS status,
                     (r.grp IS NOT NULL) AS rated,
                     (cv.grp IS NOT NULL OR m.grp IS NOT NULL) AS has_meta
              FROM deduped d
              JOIN group_read gr ON gr.grp = d.grp
              LEFT JOIN rated_groups r ON r.grp = d.grp
              LEFT JOIN cv_groups cv ON cv.grp = d.grp
              LEFT JOIN manual_groups m ON m.grp = d.grp)
          SELECT count(*) FILTER (WHERE rated),
                 count(*) FILTER (WHERE rated AND has_meta),
                 count(*) FILTER (WHERE status = 'read' AND NOT rated),
                 count(*) FILTER (WHERE status = 'read' AND NOT rated AND has_meta),
                 count(*) FILTER (WHERE status = 'unread'),
                 count(*) FILTER (WHERE status = 'unread' AND has_meta)
          FROM classified"
    );
    let row = connection
        .query_one(sql.as_str(), &[&user_id])
        .await
        .map_err(query_error)?;
    let (rated_total, rated_with, read_total, read_with, unread_total, unread_with): (
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = (
        row.get(0),
        row.get(1),
        row.get(2),
        row.get(3),
        row.get(4),
        row.get(5),
    );
    Ok(CreatorSummaryCoverage {
        rated_issues_total: rated_total,
        rated_issues_with_creator_metadata: rated_with,
        ratings_complete: rated_with >= rated_total,
        read_unrated_issues_total: read_total,
        read_unrated_issues_with_creator_metadata: read_with,
        read_unrated_complete: read_with >= read_total,
        unread_issues_total: unread_total,
        unread_issues_with_creator_metadata: unread_with,
        upcoming_complete: unread_with >= unread_total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(id: i64, thread_id: i64) -> OwnedIssue {
        OwnedIssue {
            id,
            status: "read".to_string(),
            thread_id,
            thread_title: format!("Series {thread_id}"),
            issue_number: "9".to_string(),
            queue_position: 1,
            position: 1,
        }
    }

    fn credit(external_id: i64, role: &str) -> CreatorCredit {
        CreatorCredit {
            external_id,
            roles: vec![role.to_string()],
            display_name: format!("Creator {external_id}"),
        }
    }

    fn dedupe(pairs: &[(i64, i64)]) -> IdentityDedupe {
        let canonical_by_issue: HashMap<i64, i64> = pairs.iter().copied().collect();
        let suppressed = pairs
            .iter()
            .filter(|(issue, canonical)| issue != canonical)
            .map(|(issue, _)| *issue)
            .collect();
        IdentityDedupe {
            canonical_by_issue,
            suppressed,
        }
    }

    #[test]
    fn duplicate_copies_fold_onto_the_canonical_issue() {
        let dedupe = dedupe(&[(1, 1), (2, 1), (3, 3)]);
        let mut issues = vec![issue(1, 11), issue(2, 22), issue(3, 33)];
        let mut index = issues
            .iter()
            .enumerate()
            .map(|(i, issue)| (issue.id, i))
            .collect();
        let mut credits = HashMap::from([
            (1, vec![credit(7, "writer")]),
            (
                2,
                vec![
                    credit(7, "penciler"),
                    credit(7, "writer"),
                    credit(9, "inker"),
                ],
            ),
        ]);
        let mut ratings = HashMap::from([(1, 3.0), (2, 4.0)]);
        let mut timestamps = HashMap::from([
            (1, DateTime::<Utc>::UNIX_EPOCH),
            (2, DateTime::<Utc>::UNIX_EPOCH),
        ]);
        let mut metadata = HashSet::from([1, 2]);

        apply(
            &dedupe,
            &mut issues,
            &mut index,
            &mut credits,
            &mut ratings,
            &mut timestamps,
            &mut metadata,
        );

        assert_eq!(issues.iter().map(|i| i.id).collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!(index.len(), 2);
        assert_eq!(index.get(&1), Some(&0));
        assert_eq!(index.get(&3), Some(&1));
        // The identical writer credit present on both copies collapses to one
        // row; the penciler role and the duplicate-only inker survive, and no
        // credit is attributed to the suppressed issue.
        let folded = credits.get(&1).unwrap();
        assert_eq!(folded.len(), 3);
        assert_eq!(folded[0].external_id, 7);
        assert_eq!(folded[0].roles, vec!["penciler"]);
        assert_eq!(folded[1].external_id, 7);
        assert_eq!(folded[1].roles, vec!["writer"]);
        assert_eq!(folded[2].external_id, 9);
        assert!(!credits.contains_key(&2));
        // The canonical issue's own rating wins; the duplicate rating is not
        // projected as a second comic.
        assert_eq!(ratings.get(&1), Some(&3.0));
        assert!(!ratings.contains_key(&2));
        assert_eq!(timestamps.len(), 1);
        assert_eq!(metadata, HashSet::from([1]));
        assert_eq!(dedupe.suppressed, vec![2]);
    }

    #[test]
    fn a_rated_duplicate_carries_its_rating_to_the_canonical_issue() {
        let dedupe = dedupe(&[(1, 1), (2, 1)]);
        let mut issues = vec![issue(1, 11), issue(2, 22)];
        let mut index = issues
            .iter()
            .enumerate()
            .map(|(i, issue)| (issue.id, i))
            .collect();
        let mut credits = HashMap::from([(2, vec![credit(7, "writer")])]);
        let mut ratings = HashMap::from([(2, 4.5)]);
        let mut timestamps = HashMap::new();
        let mut metadata = HashSet::from([2]);

        apply(
            &dedupe,
            &mut issues,
            &mut index,
            &mut credits,
            &mut ratings,
            &mut timestamps,
            &mut metadata,
        );

        assert_eq!(issues.iter().map(|i| i.id).collect::<Vec<_>>(), vec![1]);
        assert_eq!(ratings.get(&1), Some(&4.5));
        assert_eq!(credits.get(&1).unwrap().len(), 1);
        assert!(metadata.contains(&1));
    }

    #[test]
    fn unrelated_issues_are_untouched() {
        let dedupe = dedupe(&[(1, 1), (2, 2)]);
        let mut issues = vec![issue(1, 11), issue(2, 22)];
        let mut index = issues
            .iter()
            .enumerate()
            .map(|(i, issue)| (issue.id, i))
            .collect();
        let mut credits = HashMap::from([
            (1, vec![credit(7, "writer")]),
            (2, vec![credit(7, "writer")]),
        ]);
        let mut ratings = HashMap::from([(1, 2.0), (2, 5.0)]);
        let mut timestamps = HashMap::new();
        let mut metadata = HashSet::from([1, 2]);

        apply(
            &dedupe,
            &mut issues,
            &mut index,
            &mut credits,
            &mut ratings,
            &mut timestamps,
            &mut metadata,
        );

        assert_eq!(issues.len(), 2);
        assert_eq!(ratings.get(&1), Some(&2.0));
        assert_eq!(ratings.get(&2), Some(&5.0));
        assert_eq!(credits.len(), 2);
        assert!(dedupe.suppressed.is_empty());
    }
}
