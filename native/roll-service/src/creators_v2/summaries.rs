//! Bounded aggregation for `GET /api/v2/creators/summaries` (#8356).
//!
//! This endpoint used to hydrate the reader's candidate-thread library with
//! `load_library` in Rust and transfer every issue, credit and rating row just
//! to return a few per-key statistics. Two production requests in the #8090
//! sample read about 2.74 MB of database bytes each, 27x the R8 budget of
//! `docs/DATABASE_DEFAULTS_ADR.md`. It now aggregates only the evidence that
//! the requested keys need.
//!
//! Every statement here is set-based, owner-scoped and index-driven, and the
//! rows it transfers are bounded by the requested keys plus those keys' own
//! credited comics (#7614 R9). The semantics mirror `load_library` plus
//! `build_summaries` exactly:
//!
//! - provider credits come from the reader's own confirmed ComicVine person
//!   credits; a thread's manual credits credit an issue of that thread only
//!   when the issue carries no provider person credit at all, which is
//!   `load_library`'s fallback order;
//! - two copies of one confirmed ComicVine comic fold onto the group's
//!   canonical issue, including the read state of every copy and one effective
//!   rating per comic (`creators_v2_identity`);
//! - a rating counts toward the average only through a headline-role credit,
//!   and every credited role counts toward the reported roles;
//! - `read_unrated_count` and `upcoming_count` count credited comics, and a
//!   rated comic is reported by the rating collections only;
//! - an unknown creator is omitted key by key, and coverage stays the reader's
//!   library-wide aggregate rather than a property of the requested keys.

use super::*;

/// Credited comics of the requested people, one row per (creator, canonical
/// comic, role): the comic's folded read state, its one effective rating and
/// the creator's display name there.
///
/// `$1` is the requested person ids and `$2` the reader id. Every returned row
/// descends from a credit the requested people hold in the reader's own
/// library, so the transfer is bounded by the requested keys and their comics.
pub(super) const CREDITED_ISSUES: &str = "WITH live AS MATERIALIZED (
        SELECT i.id::bigint AS id, i.status, i.thread_id::bigint AS thread_id
        FROM threads t JOIN issues i ON i.thread_id = t.id
        WHERE t.user_id = $2 AND i.merged_into_issue_id IS NULL),
    credited_roles AS MATERIALIZED (
        SELECT DISTINCT ce.comicvine_id AS creator_id, m.issue_id::bigint AS issue_id,
               ce.role
        FROM comicvine_issue_entities ce
        JOIN issue_external_identity_mappings m
          ON m.external_identity_id = ce.issue_external_identity_id
        JOIN live l ON l.id = m.issue_id
        WHERE ce.kind = 'person' AND m.status = 'confirmed'
              AND ce.comicvine_id = ANY($1::bigint[])),
    credited AS MATERIALIZED (
        SELECT DISTINCT creator_id, issue_id FROM credited_roles),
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
        SELECT l.id, l.status, l.thread_id, COALESCE(i.identity_id, -l.id) AS grp
        FROM live l LEFT JOIN identity_evidence i ON i.issue_id = l.id),
    canonical AS (
        SELECT grp, MIN(id) AS canonical_id FROM grouped GROUP BY grp),
    issue_group AS (
        SELECT g.id AS issue_id, c.canonical_id
        FROM grouped g JOIN canonical c ON c.grp = g.grp),
    group_read AS (
        SELECT c.canonical_id, bool_or(g.status = 'read') AS is_read
        FROM canonical c JOIN grouped g ON g.grp = c.grp
        GROUP BY c.canonical_id),
    attributed AS MATERIALIZED (
        SELECT DISTINCT c.creator_id, ic.canonical_id, g.thread_id, gr.is_read
        FROM credited c
        JOIN issue_group ic ON ic.issue_id = c.issue_id
        JOIN grouped g ON g.id = ic.canonical_id
        JOIN group_read gr ON gr.canonical_id = ic.canonical_id),
    credited_comics AS MATERIALIZED (
        SELECT DISTINCT issue_id FROM issue_group
        WHERE canonical_id IN (SELECT canonical_id FROM attributed)),
    ratings AS (
        SELECT DISTINCT ON (ic.canonical_id) ic.canonical_id, ev.rating
        FROM events ev
        JOIN issues i ON i.id = ev.issue_id
        JOIN issue_group ic ON ic.issue_id = i.id::bigint
        WHERE ev.user_id = $2 AND ev.type = 'rate' AND ev.rating IS NOT NULL
              AND ev.undone_by_snapshot_id IS NULL
              AND i.merged_into_issue_id IS NULL
              AND ic.canonical_id IN (SELECT canonical_id FROM attributed)
        ORDER BY ic.canonical_id, ev.timestamp DESC, ev.id DESC),
    names AS (
        SELECT ce.comicvine_id AS creator_id, ic.canonical_id,
               MIN(entity.name) AS name
        FROM credited_comics cc
        JOIN issue_external_identity_mappings m ON m.issue_id = cc.issue_id
        JOIN comicvine_issue_entities ce
          ON ce.issue_external_identity_id = m.external_identity_id
             AND ce.kind = 'person'
        JOIN comicvine_entities entity
          ON entity.kind = ce.kind AND entity.comicvine_id = ce.comicvine_id
        JOIN issue_group ic ON ic.issue_id = m.issue_id
        WHERE m.status = 'confirmed' AND ce.comicvine_id = ANY($1::bigint[])
        GROUP BY ce.comicvine_id, ic.canonical_id),
    credited_comic_roles AS (
        SELECT cr.creator_id, ic.canonical_id, cr.role
        FROM credited_roles cr
        JOIN issue_group ic ON ic.issue_id = cr.issue_id
        WHERE cr.role IS NOT NULL
        GROUP BY cr.creator_id, ic.canonical_id, cr.role)
    SELECT a.creator_id, a.canonical_id, a.thread_id, a.is_read,
           r.rating, n.name, cr.role
    FROM attributed a
    LEFT JOIN ratings r ON r.canonical_id = a.canonical_id
    LEFT JOIN names n ON n.creator_id = a.creator_id
                     AND n.canonical_id = a.canonical_id
    LEFT JOIN credited_comic_roles cr
      ON cr.creator_id = a.creator_id AND cr.canonical_id = a.canonical_id
    ORDER BY a.creator_id, a.canonical_id, cr.role";

/// One row of [`CREDITED_ISSUES`].
#[derive(Debug, Clone, PartialEq)]
pub(super) struct CreditedRow {
    pub(super) creator_id: i64,
    pub(super) canonical_issue_id: i64,
    pub(super) thread_id: i64,
    pub(super) is_read: bool,
    pub(super) rating: Option<f64>,
    pub(super) display_name: Option<String>,
    pub(super) role: Option<String>,
}

/// Per-key statistics assembled from the bounded reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct KeyStatistics {
    pub(super) display_name: String,
    pub(super) roles: BTreeSet<String>,
    /// One rating per rated credited comic whose credit is a headline role.
    pub(super) headline_ratings: Vec<f64>,
    /// Credited comics that are read and have no effective rating.
    pub(super) read_unrated: BTreeSet<i64>,
    /// Credited comics that are unread and have no effective rating.
    pub(super) upcoming: BTreeSet<i64>,
}

impl KeyStatistics {
    /// True when the requested person credits nothing in the reader's library;
    /// such a key is omitted from the response.
    pub(super) fn is_unknown(&self) -> bool {
        self.roles.is_empty()
            && self.headline_ratings.is_empty()
            && self.read_unrated.is_empty()
            && self.upcoming.is_empty()
    }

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

/// Fold one credited comic into its creator's statistics. `roles` is the
/// creator's complete role set on that comic.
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

/// Read the summaries response for one reader and a validated key list.
///
/// Runs in one read transaction: coverage is the reader's library-wide
/// aggregate and the credited reads share the same snapshot.
pub(super) async fn load_summaries(
    state: &AppState,
    user_id: i32,
    keys: &[String],
) -> Result<CreatorSummariesResponse, ApiError> {
    let creator_ids: Vec<i64> = summary_ids(keys);
    let mut connection = checkout(state).await?;
    // Same discipline as `load_library`: these bounded reads are too short
    // lived for PostgreSQL's JIT to pay off, and `SET LOCAL` dies with the
    // transaction so it never leaks onto the pooled connection (#8294).
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(query_error)?;
    let connection = &*transaction;
    let coverage = creators_v2_identity::load_coverage(connection, user_id).await?;
    let mut statistics = load_credited_statistics(connection, user_id, &creator_ids).await?;
    apply_manual_credits(connection, user_id, &creator_ids, &mut statistics).await?;
    transaction.commit().await.map_err(query_error)?;
    Ok(assemble(keys, &statistics, coverage))
}

/// Decode one rating column that may arrive as `double precision` or `real`.
fn rating_column(row: &tokio_postgres::Row, index: usize) -> Result<Option<f64>, ApiError> {
    match row
        .try_get::<_, Option<f64>>(index)
        .or_else(|_| row.try_get::<_, Option<f32>>(index).map(|value| value.map(f64::from)))
    {
        Ok(value) => Ok(value),
        Err(error) => Err(query_error(error)),
    }
}

/// Group provider rows into per-creator, per-comic role sets.
fn fold_rows(
    rows: Vec<CreditedRow>,
) -> HashMap<i64, HashMap<i64, (bool, Option<f64>, String, BTreeSet<String>)>> {
    let mut folded: HashMap<i64, HashMap<i64, (bool, Option<f64>, String, BTreeSet<String>)>> =
        HashMap::new();
    for row in rows {
        let comic = folded
            .entry(row.creator_id)
            .or_default()
            .entry(row.canonical_issue_id)
            .or_insert_with(|| {
                (
                    row.is_read,
                    row.rating,
                    row.display_name.clone().unwrap_or_default(),
                    BTreeSet::new(),
                )
            });
        comic.0 |= row.is_read;
        if comic.1.is_none() {
            comic.1 = row.rating;
        }
        if comic.2.is_empty() {
            comic.2 = row.display_name.unwrap_or_default();
        }
        if let Some(role) = row.role {
            comic.3.insert(role);
        }
    }
    folded
}

/// Aggregate the requested people's own provider credits, scoped to the
/// reader's library.
async fn load_credited_statistics(
    connection: &(impl tokio_postgres::GenericClient + Sync),
    user_id: i32,
    creator_ids: &[i64],
) -> Result<HashMap<i64, KeyStatistics>, ApiError> {
    let mut statistics: HashMap<i64, KeyStatistics> = HashMap::new();
    if creator_ids.is_empty() {
        return Ok(statistics);
    }
    let rows = connection
        .query(CREDITED_ISSUES, &[&creator_ids, &user_id])
        .await
        .map_err(query_error)?;
    let decoded = rows
        .iter()
        .map(|row| {
            Ok(CreditedRow {
                creator_id: row.get(0),
                canonical_issue_id: row.get(1),
                thread_id: row.get(2),
                is_read: row.get(3),
                rating: rating_column(row, 4)?,
                display_name: row.get(5),
                role: row.get(6),
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    for (creator_id, comics) in fold_rows(decoded) {
        let entry = statistics.entry(creator_id).or_default();
        for (issue_id, (is_read, rating, name, roles)) in comics {
            attribute(entry, issue_id, is_read, rating, &name, &roles);
        }
    }
    Ok(statistics)
}

/// Fold manual (thread-level) credits for the requested people. A thread's
/// manual credits apply to its issues only when an issue has no provider
/// person credit at all, which is `load_library`'s fallback order.
async fn apply_manual_credits(
    connection: &(impl tokio_postgres::GenericClient + Sync),
    user_id: i32,
    creator_ids: &[i64],
    statistics: &mut HashMap<i64, KeyStatistics>,
) -> Result<(), ApiError> {
    if creator_ids.is_empty() {
        return Ok(());
    }
    let wanted: HashSet<i64> = creator_ids.iter().copied().collect();
    // Manual creator ids are hashed from the display name, so the name cannot
    // be matched in SQL. The rows are one thread's own credits and are read
    // per thread in position order, exactly as `load_library` does.
    let mut by_thread: HashMap<i64, Vec<(String, Option<String>)>> = HashMap::new();
    for row in connection
        .query(MANUAL_CREDIT_ROWS, &[&user_id, &Option::<Vec<i64>>::None])
        .await
        .map_err(query_error)?
    {
        by_thread
            .entry(row.get(0))
            .or_default()
            .push((row.get(1), row.get(2)));
    }
    // thread id -> credited creators with their name and roles
    let mut thread_credits: HashMap<i64, Vec<(i64, String, BTreeSet<String>)>> = HashMap::new();
    for (thread_id, rows) in &by_thread {
        for credit in extract_manual_credits(rows) {
            if !wanted.contains(&credit.external_id) {
                continue;
            }
            thread_credits.entry(*thread_id).or_default().push((
                credit.external_id,
                credit.display_name,
                credit.roles.into_iter().collect(),
            ));
        }
    }
    if thread_credits.is_empty() {
        return Ok(());
    }
    let mut thread_ids: Vec<i64> = thread_credits.keys().copied().collect();
    thread_ids.sort_unstable();
    let attributed = group_thread_issues(connection, user_id, &thread_ids).await?;
    for (thread_id, issues) in attributed {
        let Some(credits) = thread_credits.get(&thread_id) else {
            continue;
        };
        for (issue_id, is_read, rating, has_provider_credit) in issues {
            if has_provider_credit {
                continue;
            }
            for (creator_id, name, roles) in credits {
                let entry = statistics.entry(*creator_id).or_default();
                attribute(entry, issue_id, is_read, rating, name, roles);
            }
        }
    }
    Ok(())
}

/// The reader's owned comics in `thread_ids`, folded onto their canonical
/// identity group, with one effective rating and whether provider person
/// credits exist for the comic.
async fn group_thread_issues(
    connection: &(impl tokio_postgres::GenericClient + Sync),
    user_id: i32,
    thread_ids: &[i64],
) -> Result<HashMap<i64, Vec<(i64, bool, Option<f64>, bool)>>, ApiError> {
    let mut by_thread: HashMap<i64, Vec<(i64, bool, Option<f64>, bool)>> = HashMap::new();
    for row in connection
        .query(THREAD_ISSUES, &[&user_id, &thread_ids])
        .await
        .map_err(query_error)?
    {
        let issue_id: i64 = row.get(0);
        let is_read: String = row.get(1);
        let thread_id: i64 = row.get(2);
        let has_provider_credit: bool = row.get(3);
        by_thread
            .entry(thread_id)
            .or_default()
            .push((issue_id, is_read == "read", None, has_provider_credit));
    }
    let ratings: HashMap<i64, f64> = connection
        .query(THREAD_RATINGS, &[&user_id, &thread_ids])
        .await
        .map_err(query_error)?
        .iter()
        .map(|row| Ok((row.get::<_, i64>(0), rating_column(row, 1)?.unwrap_or_default())))
        .collect::<Result<_, ApiError>>()?;
    for issues in by_thread.values_mut() {
        for issue in issues.iter_mut() {
            issue.2 = ratings.get(&issue.0).copied();
        }
    }
    Ok(by_thread)
}

/// Report one item per requested known key, in key order, with library-wide
/// coverage.
pub(super) fn assemble(
    keys: &[String],
    statistics: &HashMap<i64, KeyStatistics>,
    coverage: CreatorSummaryCoverage,
) -> CreatorSummariesResponse {
    let mut summaries = BTreeMap::new();
    for key in keys {
        let Some(creator_id) = parse_creator_key(key) else {
            continue;
        };
        let Some(item) = statistics.get(&creator_id) else {
            continue;
        };
        if item.is_unknown() {
            continue;
        }
        summaries.insert(key.clone(), item.item(key));
    }
    CreatorSummariesResponse {
        summaries,
        coverage,
    }
}
