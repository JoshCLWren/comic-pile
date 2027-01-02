use super::*;
use super::discovery::*;
use super::discovery_ranking::{ranked_discovery_sql, DISCOVERY_VIEWS};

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

/// One set-based statement mirroring the library read this loader replaces:
/// canonical election follows `creators_v2_identity::DEDUPE` (#6241 direct
/// mappings plus #7630 catalog links, smallest issue id wins), per-issue
/// ratings follow `LIBRARY_RATINGS` (latest effective event, reader scoped),
/// and the group fold follows `creators_v2_identity::apply` (canonical
/// evidence wins, then the smallest issue id; a read copy marks the whole
/// group read). Manual thread credits count only for an issue that has no
/// provider person credit, as in `load_library`. Coverage stays with the
/// shared `load_coverage` so the discovery coverage equals the list coverage
/// by construction.
pub(super) fn discovery_aggregate_sql() -> String {
    let normalized_role = normalized_sql_field("role");
    let statistics = format!(
        "WITH candidate_issues AS (
            SELECT i.id::bigint AS id, i.status::text AS status,
                   i.thread_id::bigint AS thread_id,
                   i.catalog_issue_id::bigint AS catalog_issue_id
            FROM threads t JOIN issues i ON i.thread_id = t.id
            WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL),
        identity_evidence AS (
            SELECT m.issue_id::bigint AS issue_id,
                   m.external_identity_id::bigint AS identity_id
            FROM issue_external_identity_mappings m
            JOIN external_identities e ON e.id = m.external_identity_id
            JOIN candidate_issues ci ON ci.id = m.issue_id
            WHERE m.status = 'confirmed' AND e.provider = 'comicvine'
                  AND e.entity_type = 'issue'
            UNION ALL
            SELECT ci.id, cd.canonical_external_identity_id::bigint
            FROM candidate_issues ci
            JOIN catalog_issues cd ON cd.id = ci.catalog_issue_id
            JOIN external_identities e ON e.id = cd.canonical_external_identity_id
            WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'),
        issue_identity AS (
            SELECT issue_id, MIN(identity_id) AS identity_id
            FROM identity_evidence
            GROUP BY issue_id),
        issue_groups AS (
            SELECT ci.id, ci.status, COALESCE(ii.identity_id, -ci.id) AS grp
            FROM candidate_issues ci
            LEFT JOIN issue_identity ii ON ii.issue_id = ci.id),
        canonical_map AS (
            SELECT g.id, c.canonical_id
            FROM issue_groups g
            JOIN (SELECT grp, MIN(id) AS canonical_id
                  FROM issue_groups GROUP BY grp) c ON c.grp = g.grp),
        group_state AS (
            SELECT cm.canonical_id, BOOL_OR(g.status = 'read') AS any_read
            FROM canonical_map cm
            JOIN issue_groups g ON g.id = cm.id
            GROUP BY cm.canonical_id),
        canonical_state AS (
            SELECT gs.canonical_id,
                   CASE WHEN gs.any_read THEN 'read' ELSE cs.status END AS status
            FROM group_state gs
            JOIN issue_groups cs ON cs.id = gs.canonical_id),
        issue_ratings AS (
            SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint AS issue_id,
                   ev.rating, ev.timestamp
            FROM events ev
            JOIN candidate_issues ci ON ci.id = ev.issue_id
            WHERE ev.user_id = $1 AND ev.type = 'rate' AND ev.rating IS NOT NULL
                  AND ev.undone_by_snapshot_id IS NULL
            ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC),
        group_rating_pick AS (
            SELECT cm.canonical_id, ir.issue_id, ir.rating, ir.timestamp,
                   ROW_NUMBER() OVER (
                       PARTITION BY cm.canonical_id
                       ORDER BY (ir.issue_id = cm.canonical_id) DESC, ir.issue_id
                   ) AS rn
            FROM canonical_map cm
            JOIN issue_ratings ir ON ir.issue_id = cm.id),
        group_timestamp_pick AS (
            SELECT canonical_id, timestamp,
                   ROW_NUMBER() OVER (PARTITION BY canonical_id ORDER BY rn) AS trn
            FROM group_rating_pick
            WHERE timestamp IS NOT NULL),
        provider_credits AS (
            SELECT ci.id AS issue_id, ce.comicvine_id AS creator_id,
                   entity.name AS display_name, ce.role AS role
            FROM candidate_issues ci
            JOIN issue_external_identity_mappings m
              ON m.issue_id = ci.id::integer
             AND m.status = 'confirmed'
            JOIN external_identities e
              ON e.id = m.external_identity_id
             AND e.provider = 'comicvine'
            JOIN comicvine_issue_entities ce
              ON ce.issue_external_identity_id = m.external_identity_id
             AND ce.kind = 'person'
            JOIN comicvine_entities entity
              ON entity.kind = ce.kind
             AND entity.comicvine_id = ce.comicvine_id),
        manual_credits AS (
            SELECT ci.id AS issue_id, manual.creator_id,
                   manual.display_name, manual.role
            FROM unnest($2::bigint[], $3::bigint[], $4::text[], $5::text[])
              AS manual(creator_id, thread_id, display_name, role)
            JOIN candidate_issues ci ON ci.thread_id = manual.thread_id
            WHERE NOT EXISTS (
                SELECT 1 FROM provider_credits pc WHERE pc.issue_id = ci.id)),
        all_credits AS (
            SELECT issue_id, creator_id, display_name,
                   CASE lower({normalized_role})
                       WHEN 'cover artist' THEN 'cover'
                       WHEN 'penciller' THEN 'penciler'
                       ELSE nullif(lower({normalized_role}), '')
                   END AS normalized_role
            FROM (
                SELECT issue_id, creator_id, display_name, role FROM provider_credits
                UNION ALL
                SELECT issue_id, creator_id, display_name, role FROM manual_credits) sub),
        canonical_credits AS (
            SELECT cm.canonical_id, ac.creator_id,
                   MIN(ac.display_name) AS display_name,
                   array_remove(array_agg(DISTINCT ac.normalized_role), NULL) AS roles
            FROM all_credits ac
            JOIN canonical_map cm ON cm.id = ac.issue_id
            GROUP BY cm.canonical_id, ac.creator_id),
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
                   cs.status, rp.rating, tp.timestamp AS rating_timestamp,
                   EXISTS (
                       SELECT 1 FROM unnest(cc.roles) AS r(role)
                       WHERE r.role = ANY(ARRAY[
                           'writer', 'artist', 'penciler', 'inker', 'colorist', 'letterer'
                       ])
                   ) AS headline
            FROM canonical_credits cc
            JOIN canonical_state cs ON cs.canonical_id = cc.canonical_id
            LEFT JOIN group_rating_pick rp
                ON rp.canonical_id = cc.canonical_id AND rp.rn = 1
            LEFT JOIN group_timestamp_pick tp
                ON tp.canonical_id = cc.canonical_id AND tp.trn = 1),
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
        HAVING count(*) FILTER (WHERE cc.rating IS NOT NULL AND cc.headline) >= 1",
    );
    ranked_discovery_sql(&statistics)
}

/// One statistics row (the first seventeen columns) as a profile.
pub(super) fn profile_from_row(row: &tokio_postgres::Row) -> DiscoveryProfile {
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
    DiscoveryProfile {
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
    }
}

/// Build the response from ranked rows: only creators a view shows, each row
/// repeating the per-view eligible totals after the statistics. No rows means
/// no creator is eligible for any view.
pub(super) fn response_from_ranked_rows(
    rows: &[tokio_postgres::Row],
    coverage: CreatorDiscoveryCoverage,
) -> CreatorDiscoveryResponse {
    let totals: [i64; DISCOVERY_VIEWS] = rows
        .first()
        .map(|row| std::array::from_fn(|view| row.get(17 + view)))
        .unwrap_or_default();
    let profiles = rows.iter().map(profile_from_row).collect();
    let mut response = build_discovery_response(profiles, coverage);
    for (view, total) in response.views.iter_mut().zip(totals) {
        view.total = total;
        view.truncated = total > view.max_entries;
    }
    response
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
    // No thread-id round trip: the aggregate scopes through `threads.user_id`
    // itself, and the manual-credit read is owner-scoped the same way with
    // `None`. The aggregate returns only creators a view shows; the manual
    // credit rows are the one part that grows, with the reader's hand-entered
    // credits.
    let manual_rows = load_manual_credit_rows(connection, user_id, None).await?;
    let manual = discovery_manual_columns(&manual_rows);
    let sql = discovery_aggregate_sql();
    let rows = connection
        .query(
            sql.as_str(),
            &[
                &user_id,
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
    transaction.commit().await.map_err(query_error)?;
    Ok(response_from_ranked_rows(
        &rows,
        CreatorDiscoveryCoverage {
            rated_issues_total: coverage.rated_issues_total,
            rated_issues_with_creator_metadata: coverage.rated_issues_with_creator_metadata,
            ratings_complete: coverage.ratings_complete,
        },
    ))
}
