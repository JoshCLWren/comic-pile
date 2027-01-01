//! Bounded aggregation for `GET /api/v2/creators/summaries` (#8356).
//!
//! This endpoint used to hydrate the reader's candidate-thread library with
//! `load_library` in Rust and transfer every issue, credit and rating row just
//! to return a few per-key statistics. Two production requests in the #8090
//! sample read about 2.74 MB of database bytes each, 27x the R8 budget of
//! `docs/DATABASE_DEFAULTS_ADR.md`. It now aggregates only the evidence that
//! the requested keys need, in one bounded set-based statement.
//!
//! The aggregation mirrors `load_library` plus `build_summaries`:
//!
//! - candidate threads are the same `candidate_threads` the scoped library
//!   loader uses, and grouping is limited to the candidate issues the old
//!   `load_dedupe(issue_filter)` used;
//! - provider credits come from the reader's own confirmed ComicVine person
//!   credits; a thread's manual credits credit an issue of that thread only
//!   when the issue carries no provider person credit at all, which is
//!   `load_library`'s fallback order, and manual credits fold onto the
//!   canonical identity group before counting;
//! - two copies of one confirmed ComicVine comic fold onto the group's
//!   canonical issue through one elected identity (`MIN(identity_id)`), never
//!   fanning out across multiple confirmed evidence rows;
//! - one effective rating per comic uses the old precedence: the canonical
//!   copy's own rating first, else the lowest issue id in the group;
//! - provider and manual roles normalize through `normalize_manual_role`'s
//!   rules before role reporting and headline-rating membership;
//! - a rating counts toward the average only through a headline-role credit,
//!   and every credited role counts toward the reported roles;
//! - `read_unrated_count` and `upcoming_count` count credited comics, and a
//!   rated comic is reported by the rating collections only;
//! - the display name is deterministic: the name on the lowest canonical
//!   issue id, with `MIN` within that issue;
//! - an unknown creator is omitted key by key, a credited issue with no role
//!   still makes its creator known, and coverage stays the reader's
//!   library-wide aggregate rather than a property of the requested keys.

use super::*;

/// Per-creator aggregates over the requested people's credited comics.
///
/// `$1` user id, `$2` candidate thread ids, `$3` requested creator ids, and
/// `$4..$7` the manual credit rows already parsed from those candidate
/// threads (creator id, thread id, display name, normalized role with a NULL
/// row for a role-less credit). Every returned row is one requested creator
/// with at least one credited canonical comic, so the transfer is bounded by
/// the requested keys rather than by the library.
pub(super) fn summary_aggregate_sql() -> String {
    let normalized_role = normalized_sql_field("role");
    format!(
        "WITH candidate_issues AS MATERIALIZED (
        SELECT i.id::bigint AS id, i.status::text AS status,
               i.thread_id::bigint AS thread_id
        FROM threads t JOIN issues i ON i.thread_id = t.id
        WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
              AND i.thread_id = ANY($2::bigint[])),
    provider_flag AS MATERIALIZED (
        SELECT DISTINCT ci.id AS issue_id
        FROM candidate_issues ci
        JOIN issue_external_identity_mappings m ON m.issue_id = ci.id::integer
        JOIN external_identities e ON e.id = m.external_identity_id
        JOIN comicvine_issue_entities ce
          ON ce.issue_external_identity_id = m.external_identity_id
         AND ce.kind = 'person'
        JOIN comicvine_entities entity
          ON entity.kind = ce.kind
         AND entity.comicvine_id = ce.comicvine_id
        WHERE m.status = 'confirmed' AND e.provider = 'comicvine'),
    identity_evidence AS (
        SELECT ci.id AS issue_id, m.external_identity_id::bigint AS identity_id
        FROM candidate_issues ci
        JOIN issue_external_identity_mappings m ON m.issue_id = ci.id::integer
        JOIN external_identities e ON e.id = m.external_identity_id
        WHERE m.status = 'confirmed' AND e.provider = 'comicvine'
              AND e.entity_type = 'issue'
        UNION ALL
        SELECT ci.id, catalog.canonical_external_identity_id::bigint
        FROM candidate_issues ci
        JOIN issues i ON i.id = ci.id::integer
        JOIN catalog_issues catalog ON catalog.id = i.catalog_issue_id
        JOIN external_identities e ON e.id = catalog.canonical_external_identity_id
        WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'),
    identity AS (
        SELECT issue_id, MIN(identity_id) AS identity_id
        FROM identity_evidence
        GROUP BY issue_id),
    grouped AS MATERIALIZED (
        SELECT ci.id, ci.status, ci.thread_id,
               COALESCE(identity.identity_id, -ci.id) AS grp
        FROM candidate_issues ci
        LEFT JOIN identity ON identity.issue_id = ci.id),
    issue_group AS MATERIALIZED (
        SELECT g.id AS issue_id, g.thread_id, g.grp,
               MIN(g.id) OVER (PARTITION BY g.grp) AS canonical_id,
               CASE WHEN bool_or(g.status = 'read') OVER (PARTITION BY g.grp)
                    THEN 'read' ELSE g.status END AS status
        FROM grouped g),
    canonical_state AS (
        SELECT canonical_id, status FROM issue_group WHERE issue_id = canonical_id),
    raw_ratings AS (
        SELECT DISTINCT ON (ev.issue_id)
               ev.issue_id::bigint AS issue_id, ev.rating
        FROM events ev
        JOIN candidate_issues ci ON ci.id = ev.issue_id::bigint
        WHERE ev.user_id = $1 AND ev.type = 'rate'
              AND ev.rating IS NOT NULL
              AND ev.undone_by_snapshot_id IS NULL
        ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC),
    ranked_ratings AS (
        SELECT ig.canonical_id, r.rating,
               ROW_NUMBER() OVER (
                   PARTITION BY ig.canonical_id
                   ORDER BY (r.issue_id <> ig.canonical_id), r.issue_id
               ) AS position
        FROM raw_ratings r
        JOIN issue_group ig ON ig.issue_id = r.issue_id),
    effective_rating AS (
        SELECT canonical_id, rating FROM ranked_ratings WHERE position = 1),
    provider_credits AS (
        SELECT m.issue_id::bigint AS issue_id,
               ce.comicvine_id AS creator_id,
               entity.name AS display_name,
               ce.role AS role
        FROM candidate_issues ci
        JOIN issue_external_identity_mappings m ON m.issue_id = ci.id::integer
        JOIN external_identities e ON e.id = m.external_identity_id
        JOIN comicvine_issue_entities ce
          ON ce.issue_external_identity_id = m.external_identity_id
         AND ce.kind = 'person'
        JOIN comicvine_entities entity
          ON entity.kind = ce.kind
         AND entity.comicvine_id = ce.comicvine_id
        WHERE m.status = 'confirmed' AND e.provider = 'comicvine'
              AND ce.comicvine_id = ANY($3::bigint[])),
    manual_input AS (
        SELECT creator_id, thread_id, display_name, role
        FROM unnest($4::bigint[], $5::bigint[], $6::text[], $7::text[])
          AS manual(creator_id, thread_id, display_name, role)),
    manual_credits AS (
        SELECT ci.id AS issue_id, manual.creator_id,
               manual.display_name, manual.role
        FROM manual_input manual
        JOIN candidate_issues ci ON ci.thread_id = manual.thread_id
        WHERE NOT EXISTS (
            SELECT 1 FROM provider_flag flag WHERE flag.issue_id = ci.id)),
    raw_credits AS (
        SELECT issue_id, creator_id, display_name, role FROM provider_credits
        UNION ALL
        SELECT issue_id, creator_id, display_name, role FROM manual_credits),
    all_credits AS (
        SELECT issue_id, creator_id, display_name,
               CASE lower({normalized_role})
                   WHEN 'cover artist' THEN 'cover'
                   WHEN 'penciller' THEN 'penciler'
                   ELSE nullif(lower({normalized_role}), '')
               END AS normalized_role
        FROM raw_credits),
    canonical_credits AS MATERIALIZED (
        SELECT ig.canonical_id, ac.creator_id,
               MIN(ac.display_name) AS display_name,
               array_remove(array_agg(DISTINCT ac.normalized_role), NULL) AS roles
        FROM all_credits ac
        JOIN issue_group ig ON ig.issue_id = ac.issue_id
        GROUP BY ig.canonical_id, ac.creator_id),
    creator_names AS (
        SELECT DISTINCT ON (creator_id) creator_id, display_name
        FROM canonical_credits
        ORDER BY creator_id, canonical_id, display_name),
    creator_roles AS (
        SELECT cc.creator_id,
               array_remove(array_agg(DISTINCT r.role), NULL) AS roles
        FROM canonical_credits cc
        LEFT JOIN LATERAL unnest(cc.roles) AS r(role) ON TRUE
        GROUP BY cc.creator_id),
    credited_comics AS (
        SELECT cc.creator_id, cc.canonical_id, cc.roles,
               cs.status, er.rating,
               EXISTS (
                   SELECT 1 FROM unnest(cc.roles) AS r(role)
                   WHERE r.role = ANY(ARRAY[
                       'writer', 'artist', 'penciler', 'inker', 'colorist', 'letterer'
                   ])
               ) AS headline
        FROM canonical_credits cc
        JOIN canonical_state cs ON cs.canonical_id = cc.canonical_id
        LEFT JOIN effective_rating er ON er.canonical_id = cc.canonical_id)
    SELECT cc.creator_id,
           names.display_name,
           coalesce(roles.roles, ARRAY[]::text[]) AS roles,
           (count(*) FILTER (WHERE cc.rating IS NOT NULL AND cc.headline))::bigint,
           coalesce(
               sum(cc.rating ORDER BY cc.canonical_id)
                   FILTER (WHERE cc.rating IS NOT NULL AND cc.headline),
               0
           )::double precision,
           (count(*) FILTER (WHERE cc.rating IS NULL AND cc.status = 'read'))::bigint,
           (count(*) FILTER (WHERE cc.rating IS NULL AND cc.status = 'unread'))::bigint
    FROM credited_comics cc
    JOIN creator_names names ON names.creator_id = cc.creator_id
    LEFT JOIN creator_roles roles ON roles.creator_id = cc.creator_id
    GROUP BY cc.creator_id, names.display_name, roles.roles
    ORDER BY cc.creator_id"
    )
}

/// Per-key statistics assembled from one aggregate row.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct KeyStatistics {
    pub(super) display_name: String,
    pub(super) roles: BTreeSet<String>,
    /// Headline-role rated credited comics.
    pub(super) ratings_count: i64,
    pub(super) rating_sum: f64,
    /// Credited comics that are read and have no effective rating.
    pub(super) read_unrated_count: i64,
    /// Credited comics that are unread and have no effective rating.
    pub(super) upcoming_count: i64,
}

impl KeyStatistics {
    pub(super) fn item(&self, creator_key: &str) -> CreatorSummaryItem {
        CreatorSummaryItem {
            canonical_creator_key: creator_key.to_string(),
            display_name: self.display_name.clone(),
            normalized_roles: self.roles.iter().cloned().collect(),
            average_rating: (self.ratings_count > 0)
                .then(|| round2(self.rating_sum / self.ratings_count as f64)),
            ratings_count: self.ratings_count,
            read_unrated_count: self.read_unrated_count,
            upcoming_count: self.upcoming_count,
        }
    }
}

/// Read the summaries response for one reader and a validated key list.
///
/// Runs in one read transaction: coverage is the reader's library-wide
/// aggregate and the credited aggregate shares the same snapshot.
pub(super) async fn load_summaries(
    state: &AppState,
    user_id: i32,
    keys: &[String],
) -> Result<CreatorSummariesResponse, ApiError> {
    let creator_ids = dedupe_ids(summary_ids(keys));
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
    let mut statistics = HashMap::new();
    if !creator_ids.is_empty() {
        let threads = candidate_threads(connection, user_id, &creator_ids)
            .await?
            .into_iter()
            .collect::<Vec<i64>>();
        if !threads.is_empty() {
            let manual_rows = load_manual_credit_rows(connection, user_id, Some(&threads)).await?;
            let manual = manual_credit_columns(&creator_ids, &manual_rows);
            let sql = summary_aggregate_sql();
            let rows = connection
                .query(
                    sql.as_str(),
                    &[
                        &user_id,
                        &threads,
                        &creator_ids,
                        &manual.creators,
                        &manual.threads,
                        &manual.names,
                        &manual.roles,
                    ],
                )
                .await
                .map_err(query_error)?;
            for row in &rows {
                crate::db::snapshot_cost::charge_row(row);
            }
            for row in &rows {
                let creator_id: i64 = row.get(0);
                let display_name: String = row.get(1);
                let roles: Option<Vec<Option<String>>> = row.get(2);
                let roles = roles
                    .unwrap_or_default()
                    .into_iter()
                    .flatten()
                    .collect::<BTreeSet<_>>();
                statistics.insert(
                    creator_id,
                    KeyStatistics {
                        display_name,
                        roles,
                        ratings_count: row.get(3),
                        rating_sum: row.get(4),
                        read_unrated_count: row.get(5),
                        upcoming_count: row.get(6),
                    },
                );
            }
        }
    }
    transaction.commit().await.map_err(query_error)?;
    Ok(assemble(keys, &statistics, coverage))
}

fn dedupe_ids(ids: Vec<i64>) -> Vec<i64> {
    let mut seen = HashSet::new();
    ids.into_iter().filter(|id| seen.insert(*id)).collect()
}

/// Column arrays for the manual-credit `unnest` in [`summary_aggregate_sql`].
struct ManualCreditColumns {
    creators: Vec<i64>,
    threads: Vec<i64>,
    names: Vec<Option<String>>,
    roles: Vec<Option<String>>,
}

/// Only the requested creators' credits from the candidate threads cross the
/// wire; a credit with no roles emits one NULL role row so it still makes the
/// creator known.
fn manual_credit_columns(
    creator_ids: &[i64],
    by_thread: &HashMap<i64, Vec<(String, Option<String>)>>,
) -> ManualCreditColumns {
    let wanted: HashSet<i64> = creator_ids.iter().copied().collect();
    let mut columns = ManualCreditColumns {
        creators: Vec::new(),
        threads: Vec::new(),
        names: Vec::new(),
        roles: Vec::new(),
    };
    for (thread_id, rows) in by_thread {
        for credit in extract_manual_credits(rows) {
            if !wanted.contains(&credit.external_id) {
                continue;
            }
            if credit.roles.is_empty() {
                columns.creators.push(credit.external_id);
                columns.threads.push(*thread_id);
                columns.names.push(Some(credit.display_name));
                columns.roles.push(None);
            } else {
                for role in credit.roles {
                    columns.creators.push(credit.external_id);
                    columns.threads.push(*thread_id);
                    columns.names.push(Some(credit.display_name.clone()));
                    columns.roles.push(Some(role));
                }
            }
        }
    }
    columns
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
        summaries.insert(key.clone(), item.item(key));
    }
    CreatorSummariesResponse {
        summaries,
        coverage,
    }
}
