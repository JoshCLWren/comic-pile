//! Loading the live reader library for creator analytics.

use super::*;

/// The reader's live issues, optionally limited to candidate threads.
pub(super) const LIBRARY_ISSUES: &str = "SELECT i.id::bigint, i.status, i.thread_id::bigint, i.issue_number, t.title,
                    t.queue_position::bigint, i.position::bigint
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
                   AND ($2::bigint[] IS NULL OR i.thread_id = ANY($2::bigint[]))";

/// Latest effective issue rating per owned issue.
pub(super) const LIBRARY_RATINGS: &str = "SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint, ev.rating, ev.timestamp
             FROM events ev
             JOIN issues i ON i.id = ev.issue_id
             JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND ev.user_id = $1
                   AND ev.type = 'rate' AND ev.issue_id IS NOT NULL
                   AND i.merged_into_issue_id IS NULL
                   AND ev.rating IS NOT NULL
                   AND ev.undone_by_snapshot_id IS NULL
                   AND ($2::bigint[] IS NULL OR ev.issue_id = ANY($2::bigint[]))
             ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC";

/// Historical thread-only ratings for the requested threads.
pub(super) const LIBRARY_THREAD_RATINGS: &str = "SELECT ev.id::bigint, ev.thread_id::bigint, ev.rating, ev.timestamp
             FROM events ev
             JOIN threads t ON t.id = ev.thread_id
             WHERE t.user_id = $1 AND ev.type = 'rate'
                   AND ev.rating IS NOT NULL AND ev.issue_id IS NULL
                   AND ev.undone_by_snapshot_id IS NULL
                   AND ev.thread_id = ANY($2::bigint[])
             ORDER BY ev.thread_id, ev.timestamp ASC, ev.id ASC";

/// Issues with credits for specific creators (set-based, indexed).
const SUMMARIES_ISSUES: &str = "SELECT DISTINCT i.id::bigint, i.status, i.thread_id::bigint, i.issue_number, t.title,
                    t.queue_position::bigint, i.position::bigint
             FROM issues i
             JOIN threads t ON t.id = i.thread_id
             JOIN issue_external_identity_mappings m ON m.issue_id = i.id
             JOIN external_identities e ON e.id = m.external_identity_id
             JOIN comicvine_issue_entities ce ON ce.issue_external_identity_id = e.id
             WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
                   AND m.status = 'confirmed' AND e.provider = 'comicvine'
                   AND e.entity_type = 'issue' AND ce.kind = 'person'
                   AND ce.comicvine_id = ANY($2::bigint[])
             ORDER BY i.id";

/// Credits for specific issues and creators (set-based, indexed).
const SUMMARIES_CREDITS: &str = "SELECT r.issue_id, ce.kind::text, ce.comicvine_id, entity.name,
                    array_remove(array_agg(ce.role), NULL) AS roles
             FROM (
               SELECT i.id::bigint AS issue_id, m.external_identity_id
               FROM issues i
               JOIN threads t ON t.id = i.thread_id
               JOIN issue_external_identity_mappings m ON m.issue_id = i.id
               JOIN external_identities e ON e.id = m.external_identity_id
               WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
                     AND m.status = 'confirmed' AND e.provider = 'comicvine'
                     AND e.entity_type = 'issue'
                     AND i.id = ANY($2::bigint[])
             ) r
             JOIN comicvine_issue_entities ce ON ce.issue_external_identity_id = r.external_identity_id
             JOIN comicvine_entities entity USING (kind, comicvine_id)
             WHERE ce.kind = 'person' AND ce.comicvine_id = ANY($3::bigint[])
             GROUP BY r.issue_id, ce.kind, ce.comicvine_id, entity.name
             ORDER BY r.issue_id, ce.kind, ce.comicvine_id";

/// Coverage for specific issues (scoped, set-based).
const SUMMARIES_COVERAGE: &str = "WITH scoped AS (
                SELECT i.id::bigint AS id, i.status, i.thread_id, i.catalog_issue_id::bigint AS catalog_issue_id
                FROM issues i JOIN threads t ON t.id = i.thread_id
                WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL AND i.id = ANY($2::bigint[])),
            identity_evidence AS (
                SELECT m.issue_id::bigint AS issue_id,
                       m.external_identity_id::bigint AS identity_id
                FROM issue_external_identity_mappings m
                JOIN external_identities e ON e.id = m.external_identity_id
                WHERE m.status = 'confirmed' AND e.provider = 'comicvine'
                      AND e.entity_type = 'issue'
                      AND m.issue_id IN (SELECT id::integer FROM scoped)
                UNION ALL
                SELECT l.id, ci.canonical_external_identity_id::bigint
                FROM scoped l
                JOIN catalog_issues ci ON ci.id = l.catalog_issue_id
                JOIN external_identities e ON e.id = ci.canonical_external_identity_id
                WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'),
            identity AS (
                SELECT issue_id, MIN(identity_id) AS identity_id
                FROM identity_evidence GROUP BY issue_id),
            groups AS (
                SELECT l.id, l.status, l.thread_id, COALESCE(i.identity_id, -l.id) AS grp
                FROM scoped l LEFT JOIN identity i ON i.issue_id = l.id),
            canonical AS (
                SELECT grp, MIN(id) AS canonical_id FROM groups GROUP BY grp),
            deduped AS (
                SELECT g.* FROM groups g JOIN canonical c
                  ON c.grp = g.grp AND c.canonical_id = g.id),
            group_read AS (
                SELECT grp, bool_or(status = 'read') AS is_read FROM groups GROUP BY grp),
            rated_groups AS (
                SELECT DISTINCT g.grp
                FROM events ev JOIN groups g ON g.id = ev.issue_id
                WHERE ev.type = 'rate' AND ev.rating IS NOT NULL
                      AND ev.undone_by_snapshot_id IS NULL),
            reader_identities AS MATERIALIZED (
                SELECT DISTINCT g.grp, m.external_identity_id
                FROM groups g
                JOIN issue_external_identity_mappings m ON m.issue_id = g.id::integer
                WHERE m.status = 'confirmed'),
            cv_groups AS (
                SELECT DISTINCT r.grp
                FROM reader_identities r
                JOIN comicvine_issue_entities ce ON ce.issue_external_identity_id = r.external_identity_id
                WHERE ce.kind = 'person'),
            manual_groups AS (
                SELECT DISTINCT g.grp FROM groups g
                JOIN public.thread_manual_credits mc ON mc.thread_id = g.thread_id),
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
            FROM classified";

/// Loads the live reader library for creator summaries (optimized, scoped).
/// Only loads issues, credits, ratings, and coverage for the requested creators.
pub(super) async fn load_summaries_library(
    state: &AppState,
    user_id: i32,
    creator_ids: &[i64],
) -> Result<CreatorLibrary, ApiError> {
    if creator_ids.is_empty() {
        return Ok(CreatorLibrary {
            issues: Vec::new(),
            issue_index: HashMap::new(),
            credits: HashMap::new(),
            ratings: HashMap::new(),
            rating_timestamps: HashMap::new(),
            metadata_issues: HashSet::new(),
            missing_rating_causes: HashMap::new(),
            coverage_override: None,
        });
    }

    let mut connection = checkout(state).await?;
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(query_error)?;
    let connection = &*transaction;

    // Step 1: Find all issues that have credits for the requested creators
    let issue_ids: Vec<i64> = connection
        .query(
            SUMMARIES_ISSUES,
            &[&user_id, &creator_ids],
        )
        .await
        .map_err(query_error)?
        .iter()
        .map(|row| row.get(0))
        .collect();

    if issue_ids.is_empty() {
        let coverage = load_summaries_coverage(connection, user_id, &issue_ids).await?;
        transaction.commit().await.map_err(query_error)?;
        return Ok(CreatorLibrary {
            issues: Vec::new(),
            issue_index: HashMap::new(),
            credits: HashMap::new(),
            ratings: HashMap::new(),
            rating_timestamps: HashMap::new(),
            metadata_issues: HashSet::new(),
            missing_rating_causes: HashMap::new(),
            coverage_override: Some(coverage),
        });
    }

    // Step 2: Load issues for those specific issue IDs
    let mut issues: Vec<OwnedIssue> = connection
        .query(
            "SELECT i.id::bigint, i.status, i.thread_id::bigint, i.issue_number, t.title,
                    t.queue_position::bigint, i.position::bigint
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE i.id = ANY($1::bigint[])",
            &[&issue_ids],
        )
        .await
        .map_err(query_error)?
        .iter()
        .map(|row| OwnedIssue {
            id: row.get(0),
            status: row.get(1),
            thread_id: row.get(2),
            issue_number: row.get(3),
            thread_title: row.get(4),
            queue_position: row.get(5),
            position: row.get(6),
        })
        .collect();
    issues.sort_by_key(|issue| issue.id);
    let mut issue_index: HashMap<i64, usize> = issues
        .iter()
        .enumerate()
        .map(|(index, issue)| (issue.id, index))
        .collect();

    // Step 3: Load credits only for those issues and creators
    let mut credits: HashMap<i64, Vec<CreatorCredit>> = HashMap::new();
    let mut metadata_issues: HashSet<i64> = HashSet::new();
    for row in connection
        .query(
            SUMMARIES_CREDITS,
            &[&user_id, &issue_ids, &creator_ids],
        )
        .await
        .map_err(query_error)?
    {
        let issue_id: i64 = row.get(0);
        metadata_issues.insert(issue_id);
        credits.entry(issue_id).or_default().push(creator_credits::person(&row));
    }
    for values in credits.values_mut() {
        values.sort_by(|a, b| {
            a.external_id
                .cmp(&b.external_id)
                .then(a.roles.cmp(&b.roles))
                .then(a.display_name.cmp(&b.display_name))
        });
        values.dedup_by(|a, b| a.external_id == b.external_id && a.roles == b.roles);
    }

    // Step 4: Load ratings only for those specific issues
    let mut ratings: HashMap<i64, f64> = HashMap::new();
    let mut rating_timestamps: HashMap<i64, DateTime<Utc>> = HashMap::new();
    for row in connection
        .query(
            "SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint, ev.rating, ev.timestamp
             FROM events ev
             JOIN issues i ON i.id = ev.issue_id
             JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND ev.user_id = $1
                   AND ev.type = 'rate' AND ev.issue_id IS NOT NULL
                   AND i.merged_into_issue_id IS NULL
                   AND ev.rating IS NOT NULL
                   AND ev.undone_by_snapshot_id IS NULL
                   AND ev.issue_id = ANY($2::bigint[])
             ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC",
            &[&user_id, &issue_ids],
        )
        .await
        .map_err(query_error)?
    {
        let issue_id: i64 = row.get(0);
        let rating: f64 = row
            .try_get::<_, f64>(1)
            .or_else(|_| row.try_get::<_, f32>(1).map(f64::from))
            .map_err(query_error)?;
        ratings.insert(issue_id, rating);
        if let Ok(timestamp) = row.try_get::<_, DateTime<Utc>>(2) {
            rating_timestamps.insert(issue_id, timestamp);
        }
    }

    // Step 5: Identity deduplication for the scoped issues
    let dedupe =
        creators_v2_identity::load_dedupe(connection, user_id, Some(&issue_ids)).await?;
    creators_v2_identity::apply(
        &dedupe,
        &mut issues,
        &mut issue_index,
        &mut credits,
        &mut ratings,
        &mut rating_timestamps,
        &mut metadata_issues,
    );

    // Step 6: Scoped coverage for the requested issues only
    let coverage = load_summaries_coverage(connection, user_id, &issue_ids).await?;

    transaction.commit().await.map_err(query_error)?;
    Ok(CreatorLibrary {
        issues,
        issue_index,
        credits,
        ratings,
        rating_timestamps,
        metadata_issues,
        missing_rating_causes: HashMap::new(), // Not needed for summaries
        coverage_override: Some(coverage),
    })
}

/// Load scoped coverage for the given issue IDs.
async fn load_summaries_coverage<C>(
    connection: &C,
    user_id: i32,
    issue_ids: &[i64],
) -> Result<CreatorSummaryCoverage, ApiError>
where
    C: tokio_postgres::GenericClient + Sync,
{
    if issue_ids.is_empty() {
        return Ok(CreatorSummaryCoverage {
            rated_issues_total: 0,
            rated_issues_with_creator_metadata: 0,
            ratings_complete: true,
            read_unrated_issues_total: 0,
            read_unrated_issues_with_creator_metadata: 0,
            read_unrated_complete: true,
            unread_issues_total: 0,
            unread_issues_with_creator_metadata: 0,
            upcoming_complete: true,
        });
    }
    let row = connection
        .query_one(SUMMARIES_COVERAGE, &[&user_id, &issue_ids])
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

/// Loads the live reader library for creator analytics. Reconciliation
/// duplicates are suppressed: their rating and mapping evidence has moved to
/// the canonical issue, so projecting them would duplicate creator rows.
pub(super) async fn load_library(
    state: &AppState,
    user_id: i32,
    scope: LibraryScope,
    audit_missing_ratings: bool,
) -> Result<CreatorLibrary, ApiError> {
    let mut connection = checkout(state).await?;
    // Summaries (and every other creator read through here) runs a sequence
    // of set-based statements as unnamed extended-protocol statements, so
    // PostgreSQL can re-JIT-compile each one on every request; summed over
    // the sequence that can consume the 10s deadline (#8294), as it did for
    // ambientCovers and the affinity loader. These bounded reads are too
    // short-lived for JIT to pay off, so disable it for this read
    // transaction only: `SET LOCAL` dies with the transaction and never
    // leaks onto the pooled connection.
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(query_error)?;
    let connection = &*transaction;
    let (thread_filter, coverage_override): (Option<Vec<i64>>, Option<CreatorSummaryCoverage>) =
        match &scope {
            LibraryScope::Full => (None, None),
            LibraryScope::Creators(ids) => {
                let coverage = creators_v2_identity::load_coverage(connection, user_id).await?;
                (
                    Some(candidate_threads(connection, user_id, ids).await?),
                    Some(coverage),
                )
            }
        };
    if thread_filter.as_ref().is_some_and(Vec::is_empty) {
        return Ok(CreatorLibrary {
            issues: Vec::new(),
            issue_index: HashMap::new(),
            credits: HashMap::new(),
            ratings: HashMap::new(),
            rating_timestamps: HashMap::new(),
            metadata_issues: HashSet::new(),
            missing_rating_causes: HashMap::new(),
            coverage_override,
        });
    }
    let mut issues: Vec<OwnedIssue> = connection
        .query(
            LIBRARY_ISSUES,
            &[&user_id, &thread_filter],
        )
        .await
        .map_err(query_error)?
        .iter()
        .map(|row| OwnedIssue {
            id: row.get(0),
            status: row.get(1),
            thread_id: row.get(2),
            issue_number: row.get(3),
            thread_title: row.get(4),
            queue_position: row.get(5),
            position: row.get(6),
        })
        .collect();
    issues.sort_by_key(|issue| issue.id);
    let mut issue_index: HashMap<i64, usize> = issues
        .iter()
        .enumerate()
        .map(|(index, issue)| (issue.id, index))
        .collect();
    let issue_filter: Option<Vec<i64>> = thread_filter
        .as_ref()
        .map(|_| issues.iter().map(|issue| issue.id).collect());

    let thread_manual =
        load_manual_credit_rows(connection, user_id, thread_filter.as_deref()).await?;

    let mut credits: HashMap<i64, Vec<CreatorCredit>> = HashMap::new();
    let mut metadata_issues: HashSet<i64> = HashSet::new();
    for row in connection
        .query(
            creator_credits::READER_CREDITS,
            &[&user_id, &issue_filter, &false],
        )
        .await
        .map_err(query_error)?
    {
        let issue_id: i64 = row.get(0);
        metadata_issues.insert(issue_id);
        credits.entry(issue_id).or_default().push(creator_credits::person(&row));
    }
    for issue in &issues {
        if credits.contains_key(&issue.id) {
            continue;
        }
        if let Some(rows) = thread_manual.get(&issue.thread_id) {
            let found = extract_manual_credits(rows);
            if !found.is_empty() {
                metadata_issues.insert(issue.id);
                credits.insert(issue.id, found);
            }
        }
    }
    for values in credits.values_mut() {
        values.sort_by(|a, b| {
            a.external_id
                .cmp(&b.external_id)
                .then(a.roles.cmp(&b.roles))
                .then(a.display_name.cmp(&b.display_name))
        });
        values.dedup_by(|a, b| a.external_id == b.external_id && a.roles == b.roles);
    }

    let mut ratings: HashMap<i64, f64> = HashMap::new();
    let mut rating_timestamps: HashMap<i64, DateTime<Utc>> = HashMap::new();
    for row in connection
        .query(
            LIBRARY_RATINGS,
            &[&user_id, &issue_filter],
        )
        .await
        .map_err(query_error)?
    {
        let issue_id: i64 = row.get(0);
        let rating: f64 = row
            .try_get::<_, f64>(1)
            .or_else(|_| row.try_get::<_, f32>(1).map(f64::from))
            .map_err(query_error)?;
        ratings.insert(issue_id, rating);
        if let Ok(timestamp) = row.try_get::<_, DateTime<Utc>>(2) {
            rating_timestamps.insert(issue_id, timestamp);
        }
    }

    // #6241: two unmerged threads can hold the same confirmed ComicVine issue.
    // Fold those copies onto one canonical issue before auditing or projecting
    // credits and ratings, so a single comic never counts twice for a creator.
    let dedupe =
        creators_v2_identity::load_dedupe(connection, user_id, issue_filter.as_deref()).await?;
    creators_v2_identity::apply(
        &dedupe,
        &mut issues,
        &mut issue_index,
        &mut credits,
        &mut ratings,
        &mut rating_timestamps,
        &mut metadata_issues,
    );

    // Read-without-rating audit causes (issue #3175), matching Python's
    // `classify_issue_ids` contract so metric drilldowns can expose
    // `missing_rating_cause` for read issues without an effective rating.
    let mut missing_rating_causes: HashMap<i64, String> = HashMap::new();
    let read_without_rating: Vec<i64> = issues
        .iter()
        .filter(|issue| issue.status == "read" && !ratings.contains_key(&issue.id))
        .map(|issue| issue.id)
        .collect();
    if audit_missing_ratings && !read_without_rating.is_empty() {
        // Thread-level historical ratings for threads that own the population.
        let thread_ids: Vec<i64> = {
            let mut set: HashSet<i64> = HashSet::new();
            for issue_id in &read_without_rating {
                if let Some(issue) = issue_index.get(issue_id).map(|i| &issues[*i]) {
                    set.insert(issue.thread_id);
                }
            }
            let mut v: Vec<i64> = set.into_iter().collect();
            v.sort_unstable();
            v
        };

        #[derive(Clone)]
        struct ThreadHistoricalRating {
            _event_id: i64,
            rating: f64,
            _recorded_at: Option<DateTime<Utc>>,
        }
        let mut thread_historical: HashMap<i64, Vec<ThreadHistoricalRating>> = HashMap::new();
        if !thread_ids.is_empty() {
            for row in connection
                .query(LIBRARY_THREAD_RATINGS, &[&user_id, &thread_ids])
                .await
                .map_err(query_error)?
            {
                let event_id: i64 = row.get(0);
                let thread_id: i64 = row.get(1);
                let rating: f64 = row
                    .try_get::<_, f64>(2)
                    .or_else(|_| row.try_get::<_, f32>(2).map(f64::from))
                    .map_err(query_error)?;
                let recorded_at = row.try_get::<_, DateTime<Utc>>(3).ok();
                thread_historical
                    .entry(thread_id)
                    .or_default()
                    .push(ThreadHistoricalRating {
                        _event_id: event_id,
                        rating,
                        _recorded_at: recorded_at,
                    });
            }
        }

        // Distinct mapping statuses per requested issue.
        let mut mapping_statuses: HashMap<i64, Vec<String>> = HashMap::new();
        for row in connection
            .query(
                "SELECT DISTINCT issue_id::bigint, status
                 FROM issue_external_identity_mappings
                 WHERE issue_id = ANY($1::bigint[])",
                &[&read_without_rating],
            )
            .await
            .map_err(query_error)?
        {
            let issue_id: i64 = row.get(0);
            let status: String = row.get(1);
            mapping_statuses.entry(issue_id).or_default().push(status);
        }
        for statuses in mapping_statuses.values_mut() {
            statuses.sort();
            statuses.dedup();
        }

        // Edition/duplicate conflicts: requested read-without-rating issues that
        // share a confirmed external identity with another owned read issue.
        let mut duplicate_issue_ids: HashMap<i64, Vec<i64>> = HashMap::new();
        let mut requested_identities: HashMap<i64, HashSet<i64>> = HashMap::new();
        for row in connection
            .query(
                "SELECT issue_id::bigint, external_identity_id::bigint
                 FROM issue_external_identity_mappings
                 WHERE issue_id = ANY($1::bigint[]) AND status = 'confirmed'",
                &[&read_without_rating],
            )
            .await
            .map_err(query_error)?
        {
            let issue_id: i64 = row.get(0);
            let external_identity_id: i64 = row.get(1);
            requested_identities
                .entry(issue_id)
                .or_default()
                .insert(external_identity_id);
        }
        let shared_identities: Vec<i64> = {
            let mut set: HashSet<i64> = HashSet::new();
            for ids in requested_identities.values() {
                set.extend(ids.iter().copied());
            }
            let mut v: Vec<i64> = set.into_iter().collect();
            v.sort_unstable();
            v
        };
        if !shared_identities.is_empty() {
            let mut by_identity: HashMap<i64, HashSet<i64>> = HashMap::new();
            for row in connection
                .query(
                    "SELECT m.issue_id::bigint, m.external_identity_id::bigint
                     FROM issue_external_identity_mappings m
                     JOIN issues i ON i.id = m.issue_id
                     JOIN threads t ON t.id = i.thread_id
                     WHERE t.user_id = $1 AND i.status = 'read'
                           AND i.merged_into_issue_id IS NULL
                           AND m.status = 'confirmed'
                           AND NOT (i.id = ANY($3::bigint[]))
                           AND m.external_identity_id = ANY($2::bigint[])",
                    &[&user_id, &shared_identities, &dedupe.suppressed],
                )
                .await
                .map_err(query_error)?
            {
                let issue_id: i64 = row.get(0);
                let external_identity_id: i64 = row.get(1);
                by_identity
                    .entry(external_identity_id)
                    .or_default()
                    .insert(issue_id);
            }
            for (issue_id, identities) in &requested_identities {
                let mut others: HashSet<i64> = HashSet::new();
                for identity_id in identities {
                    if let Some(members) = by_identity.get(identity_id) {
                        others.extend(members.iter().copied());
                    }
                }
                others.remove(issue_id);
                if !others.is_empty() {
                    let mut v: Vec<i64> = others.into_iter().collect();
                    v.sort_unstable();
                    duplicate_issue_ids.insert(*issue_id, v);
                }
            }
        }

        // Unrated read issue counts per thread over the full library.
        let mut thread_unrated_counts: HashMap<i64, i64> = HashMap::new();
        for issue in &issues {
            if issue.status == "read" && !ratings.contains_key(&issue.id) {
                *thread_unrated_counts.entry(issue.thread_id).or_default() += 1;
            }
        }

        fn agreed_historical_rating(entries: &[ThreadHistoricalRating]) -> Option<f64> {
            let mut values: Vec<f64> = entries.iter().map(|e| e.rating).collect();
            values.sort_by(|a, b| a.total_cmp(b));
            values.dedup_by(|a, b| a.total_cmp(b) == std::cmp::Ordering::Equal);
            if values.len() == 1 {
                values.first().copied()
            } else {
                None
            }
        }

        for issue_id in &read_without_rating {
            let Some(issue) = issue_index.get(issue_id).map(|i| &issues[*i]) else {
                continue;
            };
            let thread_id = issue.thread_id;
            let historical = thread_historical.get(&thread_id);
            let duplicates = duplicate_issue_ids.get(issue_id);
            let statuses = mapping_statuses.get(issue_id);
            let unrated_read_in_thread =
                thread_unrated_counts.get(&thread_id).copied().unwrap_or(1);

            let cause = if duplicates.is_some_and(|v| !v.is_empty()) {
                "edition_conflict".to_string()
            } else if let Some(entries) = historical.filter(|e| !e.is_empty()) {
                if agreed_historical_rating(entries).is_none() || unrated_read_in_thread != 1 {
                    "ambiguous_thread_rating".to_string()
                } else {
                    "missing_rate_event".to_string()
                }
            } else if !statuses.is_some_and(|s| s.iter().any(|v| v == "confirmed")) {
                "unresolved_mapping".to_string()
            } else {
                "no_source_rating".to_string()
            };
            missing_rating_causes.insert(*issue_id, cause);
        }
    }

    transaction.commit().await.map_err(query_error)?;
    Ok(CreatorLibrary {
        issues,
        issue_index,
        credits,
        ratings,
        rating_timestamps,
        metadata_issues,
        missing_rating_causes,
        coverage_override,
    })
}