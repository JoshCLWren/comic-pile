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

/// Bounded query returning one row per (requested creator, attributed issue)
/// with that issue's folded read status, latest effective rating and the
/// creator's credit name/role on it. Internal scans may touch the whole
/// library, but only matched rows are sent over the wire, so transfer stays
/// proportional to the requested creators, not the library size.
pub(super) const SUMMARY_SQL: &str = r#"
WITH live AS (
    SELECT i.id::bigint AS id, i.status, i.catalog_issue_id
    FROM issues i
    JOIN threads t ON t.id = i.thread_id
    WHERE t.user_id = $2 AND i.merged_into_issue_id IS NULL
),
identity_evidence AS (
    SELECT m.issue_id::bigint AS issue_id, m.external_identity_id::bigint AS identity_id
    FROM issue_external_identity_mappings m
    JOIN external_identities e ON e.id = m.external_identity_id
    WHERE m.status = 'confirmed' AND e.provider = 'comicvine' AND e.entity_type = 'issue'
    UNION ALL
    SELECT l.id, ci.canonical_external_identity_id::bigint
    FROM live l
    JOIN catalog_issues ci ON ci.id = l.catalog_issue_id
    JOIN external_identities e ON e.id = ci.canonical_external_identity_id
    WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
),
identity AS (
    SELECT issue_id, MIN(identity_id) AS identity_id
    FROM identity_evidence
    GROUP BY issue_id
),
groups AS (
    SELECT l.id, l.status, COALESCE(i.identity_id, -l.id) AS grp
    FROM live l LEFT JOIN identity i ON i.issue_id = l.id
),
canonical AS (
    SELECT grp, MIN(id) AS canonical_id
    FROM groups
    GROUP BY grp
),
issue_canonical AS (
    SELECT g.id AS issue_id, c.canonical_id
    FROM groups g
    JOIN canonical c ON c.grp = g.grp
),
canonical_read AS (
    SELECT c.canonical_id,
           bool_or(g.status = 'read') AS is_read,
           bool_or(g.status = 'unread') AS is_unread
    FROM canonical c
    JOIN groups g ON g.grp = c.grp
    GROUP BY c.canonical_id
),
-- Person credits for the requested creators on any owned (live) issue, then
-- folded onto the canonical issue of its identity group.
person_credits AS (
    SELECT ce.comicvine_id AS creator_id,
           ic.canonical_id AS issue_id,
           cr.is_read,
           cr.is_unread,
           entity.name AS display_name,
           ce.role AS role
    FROM issue_external_identity_mappings m
    JOIN external_identities e ON e.id = m.external_identity_id
    JOIN comicvine_issue_entities ce
      ON ce.issue_external_identity_id = m.external_identity_id AND ce.kind = 'person'
    JOIN comicvine_entities entity USING (kind, comicvine_id)
    JOIN live li ON li.id = m.issue_id
    JOIN issue_canonical ic ON ic.issue_id = m.issue_id::bigint
    JOIN canonical_read cr ON cr.canonical_id = ic.canonical_id
    WHERE e.provider = 'comicvine'
      AND e.entity_type = 'issue'
      AND m.status = 'confirmed'
      AND ce.comicvine_id = ANY($1::bigint[])
),
-- Latest effective rating folded onto each canonical issue. The canonical
-- issue's own rating wins; otherwise the oldest rated copy's rating wins,
-- matching `creators_v2_identity::apply`.
ratings AS (
    SELECT DISTINCT ON (ic.canonical_id) ic.canonical_id AS issue_id, ev.rating
    FROM events ev
    JOIN issues i ON i.id = ev.issue_id
    JOIN issue_canonical ic ON ic.issue_id = ev.issue_id::bigint
    WHERE ev.type = 'rate'
      AND ev.rating IS NOT NULL
      AND ev.undone_by_snapshot_id IS NULL
      AND i.merged_into_issue_id IS NULL
      AND ev.issue_id = ANY(SELECT issue_id FROM issue_canonical)
    ORDER BY ic.canonical_id, (i.id <> ic.canonical_id)::int, ev.timestamp DESC, ev.id DESC
)
SELECT a.creator_id, a.issue_id, a.is_read, a.is_unread, r.rating, a.display_name, a.role
FROM person_credits a
LEFT JOIN ratings r ON r.issue_id = a.issue_id
ORDER BY a.creator_id, a.issue_id, a.role
"#;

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
    is_unread: bool,
    rating: Option<f64>,
    display_name: Option<String>,
    role: Option<String>,
}

/// Run the bounded summaries read for one request inside a single transaction,
/// mirroring `load_library`'s `SET LOCAL jit = off` discipline.
pub(super) async fn load_summaries(
    state: &AppState,
    user_id: i32,
    keys: &[String],
) -> Result<CreatorSummariesResponse, ApiError> {
    let creator_ids: Vec<i64> = keys.iter().filter_map(|key| parse_creator_key(key)).collect();
    let mut connection = checkout(state).await?;
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(query_error)?;
    let connection = &*transaction;
    let coverage = creators_v2_identity::load_coverage(connection, user_id).await?;
    let wanted: HashSet<i64> = creator_ids.iter().copied().collect();
    let mut agg = load_creator_aggregates(connection, user_id, &creator_ids).await?;
    apply_manual_credits(connection, user_id, &wanted, &mut agg).await?;
    transaction.commit().await.map_err(query_error)?;
    Ok(assemble_summaries(keys, &agg, coverage))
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
            is_unread: row.get(3),
            rating: row
                .try_get::<_, Option<f64>>(4)
                .or_else(|_| row.try_get::<_, Option<f32>>(4).map(|v| v.map(f64::from)))
                .map_err(query_error)?,
            display_name: row.try_get::<_, Option<String>>(5).ok().flatten(),
            role: row.try_get::<_, Option<String>>(6).ok().flatten(),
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
            None if row.is_unread => {
                a.upcoming.insert(row.issue_id);
            }
            None => {}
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
    // NULL thread filter => every owned thread.
    let rows = connection
        .query(MANUAL_CREDIT_ROWS, &[&user_id, &None::<Vec<i64>>])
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
                    .push((
                        credit.external_id,
                        credit.display_name,
                        credit.roles.into_iter().collect(),
                    ));
            }
        }
    }
    if thread_credits.is_empty() {
        return Ok(());
    }
    let wanted_threads: Vec<i64> = thread_credits.keys().copied().collect();
    // Issues in the manual-credited threads, with thread id and status.
    let issues = connection
        .query(
            "SELECT i.id::bigint, i.status, t.id::bigint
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
        let thread_id: i64 = row.get(2);
        let is_read = status == "read";
        let is_unread = status == "unread";
        let rating = ratings.get(&issue_id).copied();
        let Some(credits) = thread_credits.get(&thread_id) else {
            continue;
        };
        for (creator_id, name, roles) in credits {
            let a = agg.entry(*creator_id).or_default();
            if a.display_name.is_none() {
                a.display_name = Some(name.clone());
            }
            a.roles.extend(roles.iter().cloned());
            match rating {
                Some(rating) if roles.iter().any(|r| HEADLINE_ROLES.contains(&r.as_str())) => {
                    if a.rated_issues.insert(issue_id) {
                        a.ratings.push(rating);
                    }
                }
                None if is_read => {
                    a.read_unrated.insert(issue_id);
                }
                None if is_unread => {
                    a.upcoming.insert(issue_id);
                }
                None => {}
                _ => {}
            }
        }
    }
    Ok(())
}

/// Assemble the wire response from the per-creator aggregates and coverage.
pub(super) fn assemble_summaries(
    keys: &[String],
    agg: &HashMap<i64, CreatorSummaryAgg>,
    coverage: CreatorSummaryCoverage,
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
        coverage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assemble_summaries_maps_aggregates_to_wire_shape() {
        let mut agg = HashMap::new();
        agg.insert(
            7,
            CreatorSummaryAgg {
                ratings: vec![4.0, 5.0, 3.0],
                rated_issues: HashSet::from([1, 2, 3]),
                read_unrated: HashSet::from([4]),
                upcoming: HashSet::from([5]),
                display_name: Some("Writer Seven".to_string()),
                roles: BTreeSet::from(["writer".to_string(), "penciler".to_string()]),
            },
        );
        let coverage = CreatorSummaryCoverage {
            rated_issues_total: 3,
            rated_issues_with_creator_metadata: 3,
            ratings_complete: true,
            read_unrated_issues_total: 1,
            read_unrated_issues_with_creator_metadata: 1,
            read_unrated_complete: true,
            unread_issues_total: 1,
            unread_issues_with_creator_metadata: 1,
            upcoming_complete: true,
        };
        let response = assemble_summaries(
            &["creator:7".to_string(), "creator:999".to_string()],
            &agg,
            coverage.clone(),
        );
        assert_eq!(response.summaries.len(), 1);
        let item = &response.summaries["creator:7"];
        assert_eq!(item.canonical_creator_key, "creator:7");
        assert_eq!(item.display_name, "Writer Seven");
        assert_eq!(item.normalized_roles, vec!["penciler", "writer"]);
        assert_eq!(item.average_rating, Some(4.0));
        assert_eq!(item.ratings_count, 3);
        assert_eq!(item.read_unrated_count, 1);
        assert_eq!(item.upcoming_count, 1);
        assert_eq!(response.coverage, coverage);
    }
}
