use super::*;
use super::discovery::*;

// ---------------------------------------------------------------------------
// Bounded SQL-backed discovery loader (#8381)
// ---------------------------------------------------------------------------

struct DiscoveryManualColumns {
    creators: Vec<i64>,
    threads: Vec<i64>,
    names: Vec<Option<String>>,
    roles: Vec<Option<String>>,
}

fn discovery_manual_columns(
    by_thread: &std::collections::HashMap<i64, Vec<(String, Option<String>)>>,
) -> DiscoveryManualColumns {
    let mut columns = DiscoveryManualColumns {
        creators: Vec::new(),
        threads: Vec::new(),
        names: Vec::new(),
        roles: Vec::new(),
    };
    for (thread_id, rows) in by_thread {
        for credit in extract_manual_credits(rows) {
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

pub(super) fn discovery_aggregate_sql() -> String {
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
                   ev.issue_id::bigint AS issue_id, ev.rating, ev.timestamp
            FROM events ev
            JOIN candidate_issues ci ON ci.id = ev.issue_id::bigint
            WHERE ev.user_id = $1 AND ev.type = 'rate'
                  AND ev.rating IS NOT NULL
                  AND ev.undone_by_snapshot_id IS NULL
            ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC),
        ranked_ratings AS (
            SELECT ig.canonical_id, r.rating, r.timestamp,
                   ROW_NUMBER() OVER (
                       PARTITION BY ig.canonical_id
                       ORDER BY (r.issue_id <> ig.canonical_id), r.issue_id
                   ) AS position
            FROM raw_ratings r
            JOIN issue_group ig ON ig.issue_id = r.issue_id),
        effective_rating AS (
            SELECT canonical_id, rating, timestamp FROM ranked_ratings WHERE position = 1),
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
            WHERE m.status = 'confirmed' AND e.provider = 'comicvine'),
        manual_input AS (
            SELECT creator_id, thread_id, display_name, role
            FROM unnest($3::bigint[], $4::bigint[], $5::text[], $6::text[])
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
                   cs.status, er.rating, er.timestamp AS rating_timestamp,
                   EXISTS (
                       SELECT 1 FROM unnest(cc.roles) AS r(role)
                       WHERE r.role = ANY(ARRAY[
                           'writer', 'artist', 'penciler', 'inker', 'colorist', 'letterer'
                       ])
                   ) AS headline
            FROM canonical_credits cc
            JOIN canonical_state cs ON cs.canonical_id = cc.canonical_id
            LEFT JOIN effective_rating er ON er.canonical_id = cc.canonical_id),
        trend_points AS (
            SELECT cc.creator_id,
                   cc.canonical_id,
                   cc.rating,
                   cc.rating_timestamp,
                   ROW_NUMBER() OVER (
                       PARTITION BY cc.creator_id
                       ORDER BY cc.rating_timestamp, cc.canonical_id
                   ) AS rn,
                   COUNT(*) OVER (PARTITION BY cc.creator_id) AS cnt
            FROM credited_comics cc
            WHERE cc.rating IS NOT NULL AND cc.headline
                  AND cc.rating_timestamp IS NOT NULL)
        SELECT
            cc.creator_id,
            names.display_name,
            coalesce(roles.roles, ARRAY[]::text[]) AS roles,
            (count(*) FILTER (WHERE cc.rating IS NOT NULL AND cc.headline))::bigint AS rated_count,
            coalesce(sum(cc.rating) FILTER (WHERE cc.rating IS NOT NULL AND cc.headline), 0)::double precision AS rating_sum,
            percentile_cont(0.5) WITHIN GROUP (ORDER BY cc.rating)
                FILTER (WHERE cc.rating IS NOT NULL AND cc.headline) AS median_rating,
            stddev_pop(cc.rating) FILTER (WHERE cc.rating IS NOT NULL AND cc.headline) AS rating_stddev,
            min(cc.rating) FILTER (WHERE cc.rating IS NOT NULL AND cc.headline) AS min_rating,
            max(cc.rating) FILTER (WHERE cc.rating IS NOT NULL AND cc.headline) AS max_rating,
            (count(*) FILTER (WHERE cc.rating IS NOT NULL AND cc.headline AND cc.rating >= 5.0))::bigint AS top_count,
            (count(*) FILTER (WHERE cc.status = 'unread'))::bigint AS unread_count,
            (count(*) FILTER (WHERE cc.status = 'read' AND cc.rating IS NULL))::bigint AS read_unrated_count,
            coalesce(tr.trend_count, 0)::bigint AS trend_count,
            coalesce(tr.earlier_sum, 0)::double precision AS earlier_sum,
            coalesce(tr.earlier_count, 0)::bigint AS earlier_count,
            coalesce(tr.recent_sum, 0)::double precision AS recent_sum,
            coalesce(tr.recent_count, 0)::bigint AS recent_count
        FROM credited_comics cc
        JOIN creator_names names ON names.creator_id = cc.creator_id
        LEFT JOIN creator_roles roles ON roles.creator_id = cc.creator_id
        LEFT JOIN (
            SELECT creator_id,
                   count(*)::bigint AS trend_count,
                   coalesce(sum(rating) FILTER (WHERE rn <= cnt / 2), 0)::double precision AS earlier_sum,
                   (count(*) FILTER (WHERE rn <= cnt / 2))::bigint AS earlier_count,
                   coalesce(sum(rating) FILTER (WHERE rn > cnt / 2), 0)::double precision AS recent_sum,
                   (count(*) FILTER (WHERE rn > cnt / 2))::bigint AS recent_count
            FROM trend_points
            GROUP BY creator_id
        ) tr ON tr.creator_id = cc.creator_id
        GROUP BY cc.creator_id, names.display_name, roles.roles,
                 tr.trend_count, tr.earlier_sum, tr.earlier_count, tr.recent_sum, tr.recent_count
        HAVING count(*) FILTER (WHERE cc.rating IS NOT NULL AND cc.headline) >= 1
        ORDER BY cc.creator_id",
    )
}

pub(super) async fn load_discoveries(
    state: &crate::AppState,
    user_id: i32,
) -> Result<CreatorDiscoveryResponse, crate::ApiError> {
    use crate::db::query_error;
    let mut connection = checkout(state).await?;
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(query_error)?;
    let connection = &*transaction;
    let coverage = super::creators_v2_identity::load_coverage(connection, user_id).await?;
    let thread_rows = connection
        .query("SELECT id::bigint FROM threads WHERE user_id = $1", &[&user_id])
        .await
        .map_err(query_error)?;
    for row in &thread_rows {
        crate::db::snapshot_cost::charge_row(row);
    }
    let threads: Vec<i64> = thread_rows.iter().map(|row| row.get(0)).collect();
    if threads.is_empty() {
        transaction.commit().await.map_err(query_error)?;
        return Ok(build_discovery_response(
            Vec::new(),
            CreatorDiscoveryCoverage {
                rated_issues_total: coverage.rated_issues_total,
                rated_issues_with_creator_metadata: coverage.rated_issues_with_creator_metadata,
                ratings_complete: coverage.ratings_complete,
            },
        ));
    }
    let manual_rows = load_manual_credit_rows(connection, user_id, Some(&threads)).await?;
    let manual = discovery_manual_columns(&manual_rows);
    let sql = discovery_aggregate_sql();
    let rows = connection
        .query(
            sql.as_str(),
            &[
                &user_id,
                &threads,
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
    let mut profiles = Vec::new();
    for row in &rows {
        let creator_id: i64 = row.get(0);
        let display_name: String = row.get(1);
        let roles: Option<Vec<Option<String>>> = row.get(2);
        let roles: std::collections::BTreeSet<String> = roles
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .collect();
        let rated_count: i64 = row.get(3);
        let rating_sum: f64 = row.get(4);
        let median: Option<f64> = row.get(5);
        let stddev: Option<f64> = row.get(6);
        let min: Option<f64> = row.get(7);
        let max: Option<f64> = row.get(8);
        let top_count: i64 = row.get(9);
        let unread_count: i64 = row.get(10);
        let read_unrated_count: i64 = row.get(11);
        let trend_count: i64 = row.get(12);
        let earlier_sum: f64 = row.get(13);
        let earlier_cnt: i64 = row.get(14);
        let recent_sum: f64 = row.get(15);
        let recent_cnt: i64 = row.get(16);

        let average = if rated_count > 0 {
            Some(round2(rating_sum / rated_count as f64))
        } else {
            None
        };
        let stddev = if rated_count > 0 {
            Some(round2(stddev.unwrap_or(0.0)))
        } else {
            None
        };
        let spread = if rated_count > 0 {
            Some(round2(max.unwrap_or(0.0) - min.unwrap_or(0.0)))
        } else {
            None
        };
        let top_rate = if rated_count > 0 {
            Some(round3(top_count as f64 / rated_count as f64))
        } else {
            None
        };
        let earlier_avg = if earlier_cnt > 0 {
            Some(round2(earlier_sum / earlier_cnt as f64))
        } else {
            None
        };
        let recent_avg = if recent_cnt > 0 {
            Some(round2(recent_sum / recent_cnt as f64))
        } else {
            None
        };
        profiles.push(DiscoveryProfile {
            key: format!("creator:{}", creator_id),
            display_name,
            roles: roles.into_iter().collect(),
            rated_issue_count: rated_count,
            average_rating: average,
            median_rating: median.map(round2),
            rating_stddev: stddev,
            rating_spread: spread,
            min_rating: min,
            max_rating: max,
            top_rating_rate: top_rate,
            top_rating_count: top_count,
            unread_issue_count: unread_count,
            read_unrated_issue_count: read_unrated_count,
            trend_sample_count: trend_count,
            trend_earlier_average: earlier_avg,
            trend_recent_average: recent_avg,
        });
    }
    transaction.commit().await.map_err(query_error)?;
    Ok(build_discovery_response(
        profiles,
        CreatorDiscoveryCoverage {
            rated_issues_total: coverage.rated_issues_total,
            rated_issues_with_creator_metadata: coverage.rated_issues_with_creator_metadata,
            ratings_complete: coverage.ratings_complete,
        },
    ))
}
RUST
echo written