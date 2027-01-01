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

/// Load only the data needed for a single creator's detail page.
///
/// This is a more efficient alternative to `load_library` for the detail endpoint,
/// as it loads only issues that have credits for the requested creator, rather than
/// all issues from all candidate threads.
pub(super) async fn load_detail_for_creator(
    state: &AppState,
    user_id: i32,
    creator_id: i64,
) -> Result<DetailCreatorLibrary, ApiError> {
    let mut connection = checkout(state).await?;
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(query_error)?;
    let connection = &*transaction;

    let coverage = creators_v2_identity::load_coverage(connection, user_id).await?;

    let candidate_threads =
        candidate_threads(connection, user_id, &[creator_id]).await?;

    if candidate_threads.is_empty() {
        transaction.commit().await.map_err(query_error)?;
        return Ok(DetailCreatorLibrary {
            issues: Vec::new(),
            credits: HashMap::new(),
            ratings: HashMap::new(),
            rating_timestamps: HashMap::new(),
            coverage,
            missing_rating_causes: HashMap::new(),
        });
    }

    // Get only issues that have credits for this creator
    let issue_rows = connection
        .query(
            r#"
            WITH candidate_issues AS (
                SELECT i.id::bigint AS id, i.thread_id::bigint AS thread_id,
                       i.status, i.issue_number, t.title, t.queue_position, i.position
                FROM issues i JOIN threads t ON i.thread_id = t.id
                WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
                      AND i.thread_id = ANY($2::bigint[])
            )
            SELECT DISTINCT ci.canonical_id, ci.status, ci.thread_id, ci.issue_number, 
                   ci.title, ci.queue_position, ci.position
            FROM candidate_issues ci
            JOIN issue_external_identity_mappings m
              ON m.issue_id = ci.id::integer
            JOIN external_identities e
              ON e.id = m.external_identity_id
            JOIN comicvine_issue_entities ce
              ON ce.issue_external_identity_id = m.external_identity_id
             AND ce.kind = 'person'
            JOIN comicvine_entities entity
              ON entity.kind = ce.kind
             AND entity.comicvine_id = ce.comicvine_id
            WHERE ce.comicvine_id = $3::bigint
              AND m.status = 'confirmed'
              AND e.provider = 'comicvine'
            "#,
            &[&user_id, &candidate_threads, &creator_id],
        )
        .await
        .map_err(query_error)?;

    for row in &issue_rows {
        crate::db::snapshot_cost::charge_row(row);
    }

    let issues: Vec<OwnedIssue> = issue_rows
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

    let issue_ids: Vec<i64> = issues.iter().map(|i| i.id).collect();

    // Load only ratings for these issues
    let rating_rows = connection
        .query(
            LIBRARY_RATINGS,
            &[&user_id, &Some(issue_ids.clone())],
        )
        .await
        .map_err(query_error)?;

    for row in &rating_rows {
        crate::db::snapshot_cost::charge_row(row);
    }

    let mut ratings: HashMap<i64, f64> = HashMap::new();
    let mut rating_timestamps: HashMap<i64, DateTime<Utc>> = HashMap::new();
    for row in rating_rows {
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

    // Load credits for these issues
    let credits_rows = connection
        .query(
            creator_credits::READER_CREDITS,
            &[&user_id, &Some(issue_ids), &false],
        )
        .await
        .map_err(query_error)?;

    for row in &credits_rows {
        crate::db::snapshot_cost::charge_row(row);
    }

    let mut credits: HashMap<i64, Vec<CreatorCredit>> = HashMap::new();
    let mut metadata_issues: HashSet<i64> = HashSet::new();
    for row in credits_rows {
        let issue_id: i64 = row.get(0);
        metadata_issues.insert(issue_id);
        credits.entry(issue_id).or_default().push(creator_credits::person(&row));
    }

    transaction.commit().await.map_err(query_error)?;
    Ok(DetailCreatorLibrary {
        issues,
        credits,
        ratings,
        rating_timestamps,
        coverage,
        missing_rating_causes: HashMap::new(),
    })
}
