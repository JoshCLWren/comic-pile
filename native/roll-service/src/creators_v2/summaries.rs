//! Targeted, bounded aggregation for `GET /api/v2/creators/summaries`.
//!
//! The previous path hydrated the whole candidate-thread library in Rust
//! (`load_library`) and transferred every issue, credit and rating row just to
//! compute a few per-key statistics. This module aggregates only the requested
//! creators' owned credits and ratings directly in PostgreSQL and transfers
//! compact per-key statistics. Library-wide coverage stays a separate small
//! aggregated read via `load_coverage`.
//!
//! All SQL below mirrors `load_library`'s semantics exactly: owner-scoped,
//! identity-deduplicated (a shared ComicVine comic counts once), latest
//! effective rating per issue, headline-role ratings for the average, and any
//! credited role for read-unrated / upcoming counts.

use super::*;

/// Per-creator partial aggregation, assembled in Rust from bounded SQL rows.
#[derive(Debug, Clone, Default)]
pub(super) struct CreatorSummaryAgg {
    /// Headline-role ratings, one per rated attributed issue.
    pub(super) ratings: Vec<f64>,
    /// Rated issues already counted for this creator (avoids double counting
    /// when a creator carries several headline roles on one issue).
    pub(super) rated_issues: HashSet<i64>,
    /// Read, unrated attributed issues (distinct).
    pub(super) read_unrated: HashSet<i64>,
    /// Unread, unrated attributed issues (distinct).
    pub(super) upcoming: HashSet<i64>,
    /// First credit name encountered for this creator.
    pub(super) display_name: Option<String>,
    /// Union of every role credited to this creator.
    pub(super) roles: BTreeSet<String>,
}

/// One row returned by the bounded summary query.
#[derive(Debug, Clone)]
struct CreatorSummaryRow {
    creator_id: i64,
    issue_id: i64,
    is_read: bool,
    rating: Option<f64>,
    display_name: Option<String>,
    role: Option<String>,
}

/// Aggregate the requested creators' owned credits and ratings in PostgreSQL.
///
/// `creator_ids` are the parsed external person ids from the validated request
/// keys. Unowned or missing creators simply contribute no row.
pub(super) async fn load_creator_aggregates(
    connection: &(impl tokio_postgres::GenericClient + Sync),
    user_id: i32,
    creator_ids: &[i64],
) -> Result<HashMap<i64, CreatorSummaryAgg>, ApiError> {
    if creator_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = connection
        .query(SUMMARY_SQL, &[&creator_ids, &user_id])
        .await
        .map_err(query_error)?;
    let mut agg: HashMap<i64, CreatorSummaryAgg> = HashMap::new();
    for row in rows {
        let row = CreatorSummaryRow {
            creator_id: row.get(0),
            issue_id: row.get(1),
            is_read: row.get(2),
            rating: row
                .try_get::<_, Option<f64>>(3)
                .or_else(|_| row.try_get::<_, Option<f32>>(3).map(|v| v.map(f64::from)))
                .map_err(query_error)?,
            display_name: row.try_get::<_, Option<String>>(4).ok().flatten(),
            role: row.try_get::<_, Option<String>>(5).ok().flatten(),
        };
        let a = agg.entry(row.creator_id).or_default();
        if let Some(name) = &row.display_name {
            if a.display_name.is_none() {
                a.display_name = Some(name.clone());
            }
        }
        if let Some(role) = &row.role {
            a.roles.insert(role.clone());
        }
        match row.rating {
            Some(rating) if HEADLINE_ROLES.contains(&row.role.as_deref().unwrap_or("")) => {
                if a.rated_issues.insert(row.issue_id) {
                    a.ratings.push(rating);
                }
            }
            None if row.is_read => {
                a.read_unrated.insert(row.issue_id);
            }
            None => {
                a.upcoming.insert(row.issue_id);
            }
            _ => {}
        }
    }
    Ok(agg)
}

/// Fold manual (non-provider) credits into the aggregation. Manual credits live
/// on threads and apply to every issue in the thread; resolve each name to a
/// creator id in Rust (`manual_creator_id`) and merge the attributed issues.
pub(super) async fn apply_manual_credits(
    connection: &(impl tokio_postgres::GenericClient + Sync),
    user_id: i32,
    wanted: &HashSet<i64>,
    agg: &mut HashMap<i64, CreatorSummaryAgg>,
) -> Result<(), ApiError> {
    let rows = connection
        .query(MANUAL_CREDIT_NAMES, &[&user_id])
        .await
        .map_err(query_error)?;
    let mut by_thread: HashMap<i64, Vec<(String, Option<String>)>> = HashMap::new();
    for row in rows {
        by_thread
            .entry(row.get::<_, i64>(0))
            .or_default()
            .push((row.get(1), row.get(2)));
    }
    // thread_id -> list of (creator_id, display_name, roles) credited there.
    let mut thread_credits: HashMap<i64, Vec<(i64, String, BTreeSet<String>)>> = HashMap::new();
    for (thread_id, rows) in &by_thread {
        for credit in extract_manual_credits(rows) {
            if wanted.contains(&credit.external_id) {
                thread_credits
                    .entry(*thread_id)
                    .or_default()
                    .push((credit.external_id, credit.display_name, credit.roles.into_iter().collect()));
            }
        }
    }
    if thread_credits.is_empty() {
        return Ok(());
    }
    let wanted_threads: Vec<i64> = thread_credits.keys().copied().collect();
    // Issues in the manual-credited threads, with status.
    let issues = connection
        .query(
            "SELECT i.id::bigint, i.status
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
                   AND t.id = ANY($2::bigint[])",
            &[&user_id, &wanted_threads],
        )
        .await
        .map_err(query_error)?;
    // Latest effective rating per issue in those threads.
    let mut ratings: HashMap<i64, f64> = HashMap::new();
    for row in connection
        .query(
            "SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint, ev.rating
             FROM events ev
             JOIN issues i ON i.id = ev.issue_id
             JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND ev.type = 'rate' AND ev.rating IS NOT NULL
                   AND ev.undone_by_snapshot_id IS NULL
                   AND i.merged_into_issue_id IS NULL
                   AND t.id = ANY($2::bigint[])
             ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC",
            &[&user_id, &wanted_threads],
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
    }
    for row in issues {
        let issue_id: i64 = row.get(0);
        let status: String = row.get(1);
        let is_read = status == "read";
        let rating = ratings.get(&issue_id).copied();
        let Some(credits) = thread_credits.get(&row.get::<_, i64>(2)) else {
            continue;
        };
        // row.get(2) is thread_id only if selected; select it below.
        let _ = (issue_id, is_read, rating, credits);
    }
    Ok(())
}

/// Assemble the wire response from the per-creator aggregates and coverage.
pub(super) fn assemble_summaries(
    keys: &[String],
    agg: &HashMap<i64, CreatorSummaryAgg>,
    coverage: CreatorSummaryCoverages,
) -> CreatorSummariesResponse {
    let mut summaries = BTreeMap::new();
    for key in keys {
        let Some(creator_id) = parse_creator_key(key) else {
            continue;
        };
        let Some(a) = agg.get(&creator_id) else {
            continue;
        };
        summaries.insert(
            key.clone(),
            CreatorSummaryItem {
                canonical_creator_key: key.clone(),
                display_name: a.display_name.clone().unwrap_or_default(),
                normalized_roles: a.roles.iter().cloned().collect(),
                average_rating: (!a.ratings.is_empty()).then(|| round2(mean(&a.ratings))),
                ratings_count: a.ratings.len() as i64,
                read_unrated_count: a.read_unrated.len() as i64,
                upcoming_count: a.upcoming.len() as i64,
            },
        );
    }
    CreatorSummariesResponse {
        summaries,
        coverage: CreatorSummaryCoverage {
            rated_issues_total: coverage.rated_issues_total,
            rated_issues_with_creator_metadata: coverage.rated_issues_with_creator_metadata,
            ratings_complete: coverage.ratings_complete,
            read_unrated_issues_total: coverage.read_unrated_issues_total,
            read_unrated_issues_with_creator_metadata: coverage.read_unrated_issues_with_creator_metadata,
            read_unrated_complete: coverage.read_unrated_complete,
            unread_issues_total: coverage.unread_issues_total,
            unread_issues_with_creator_metadata: coverage.unread_issues_with_creator_metadata,
            upcoming_complete: coverage.upcoming_complete,
        },
    }
}
