//! Creator discovery views.

use super::*;

// ---------------------------------------------------------------------------
// Discovery views
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct DiscoveryProfile {
    pub(super) key: String,
    pub(super) display_name: String,
    pub(super) roles: Vec<String>,
    pub(super) rated_issue_count: i64,
    pub(super) average_rating: Option<f64>,
    pub(super) median_rating: Option<f64>,
    pub(super) rating_stddev: Option<f64>,
    pub(super) rating_spread: Option<f64>,
    pub(super) min_rating: Option<f64>,
    pub(super) max_rating: Option<f64>,
    pub(super) top_rating_rate: Option<f64>,
    pub(super) top_rating_count: i64,
    pub(super) unread_issue_count: i64,
    pub(super) read_unrated_issue_count: i64,
    pub(super) trend_sample_count: i64,
    pub(super) trend_earlier_average: Option<f64>,
    pub(super) trend_recent_average: Option<f64>,
}

#[allow(dead_code)]
pub(super) fn discovery_profile(library: &CreatorLibrary, creator_id: i64) -> Option<DiscoveryProfile> {
    let attribution = attribution(library, creator_id)?;
    let ratings = creator_headline_ratings(library, creator_id, &attribution.issue_ids);
    let (average, median, stddev, spread, min, max, top_rate, top_count) = if ratings.is_empty() {
        (None, None, None, None, None, None, None, 0)
    } else {
        let min = ratings.iter().copied().fold(f64::INFINITY, f64::min);
        let max = ratings.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let top_count = ratings.iter().filter(|rating| **rating >= 5.0).count() as i64;
        (
            Some(round2(mean(&ratings))),
            Some(round2(median(&ratings))),
            Some(round2(pstdev(&ratings))),
            Some(round2(max - min)),
            Some(min),
            Some(max),
            Some(round3(top_count as f64 / ratings.len() as f64)),
            top_count,
        )
    };
    let unread_issue_count = attribution
        .issue_ids
        .iter()
        .filter(|id| {
            library
                .issue(**id)
                .map(|issue| issue.status == "unread")
                .unwrap_or(false)
        })
        .count() as i64;
    let read_unrated_issue_count = attribution
        .issue_ids
        .iter()
        .filter(|id| {
            library
                .issue(**id)
                .map(|issue| issue.status == "read")
                .unwrap_or(false)
                && !library.ratings.contains_key(id)
        })
        .count() as i64;
    // Same headline-eligible issue set as the personal average (Python
    // `rated_issue_ids`): cover-only and editorial credits never feed the trend.
    let mut trend_points: Vec<(DateTime<Utc>, i64, f64)> = attribution
        .issue_ids
        .iter()
        .copied()
        .filter(|id| {
            library
                .credits
                .get(id)
                .into_iter()
                .flatten()
                .any(|credit| credit.external_id == creator_id && has_headline_role(credit))
        })
        .filter_map(|id| {
            let rating = *library.ratings.get(&id)?;
            let timestamp = *library.rating_timestamps.get(&id)?;
            Some((timestamp, id, rating))
        })
        .collect();
    trend_points.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let midpoint = trend_points.len() / 2;
    let earlier: Vec<f64> = trend_points[..midpoint].iter().map(|point| point.2).collect();
    let recent: Vec<f64> = trend_points[midpoint..].iter().map(|point| point.2).collect();
    let trend_earlier_average = if earlier.is_empty() {
        None
    } else {
        Some(round2(mean(&earlier)))
    };
    let trend_recent_average = if recent.is_empty() {
        None
    } else {
        Some(round2(mean(&recent)))
    };
    Some(DiscoveryProfile {
        key: format!("creator:{creator_id}"),
        display_name: attribution.display_name,
        roles: attribution.roles.into_iter().collect(),
        rated_issue_count: ratings.len() as i64,
        average_rating: average,
        median_rating: median,
        rating_stddev: stddev,
        rating_spread: spread,
        min_rating: min,
        max_rating: max,
        top_rating_rate: top_rate,
        top_rating_count: top_count,
        unread_issue_count,
        read_unrated_issue_count,
        trend_sample_count: trend_points.len() as i64,
        trend_earlier_average,
        trend_recent_average,
    })
}

pub(super) fn reason(
    metric: &str,
    label: &str,
    value: f64,
    threshold: f64,
    comparison: &str,
) -> CreatorDiscoveryReason {
    CreatorDiscoveryReason {
        metric: metric.to_string(),
        label: label.to_string(),
        value: round3(value),
        threshold: round3(threshold),
        comparison: comparison.to_string(),
    }
}

pub(super) fn discovery_entry(
    profile: &DiscoveryProfile,
    reasons: Vec<CreatorDiscoveryReason>,
) -> CreatorDiscoveryEntry {
    CreatorDiscoveryEntry {
        canonical_creator_key: profile.key.clone(),
        display_name: profile.display_name.clone(),
        normalized_roles: profile.roles.clone(),
        rated_issue_count: profile.rated_issue_count,
        average_rating: profile.average_rating,
        median_rating: profile.median_rating,
        rating_stddev: profile.rating_stddev,
        rating_spread: profile.rating_spread,
        min_rating: profile.min_rating,
        max_rating: profile.max_rating,
        top_rating_rate: profile.top_rating_rate,
        top_rating_count: profile.top_rating_count,
        unread_issue_count: profile.unread_issue_count,
        read_unrated_issue_count: profile.read_unrated_issue_count,
        trend_direction: None,
        earlier_average_rating: None,
        recent_average_rating: None,
        trend_delta: None,
        trend_sample_count: 0,
        reasons,
    }
}

pub(super) fn discovery_view(
    mode: &str,
    title: &str,
    description: &str,
    min_sample: i64,
    mut entries: Vec<CreatorDiscoveryEntry>,
) -> CreatorDiscoveryView {
    let total = entries.len() as i64;
    let truncated = entries.len() > MAX_DISCOVERY_ENTRIES;
    entries.truncate(MAX_DISCOVERY_ENTRIES);
    CreatorDiscoveryView {
        mode: mode.to_string(),
        title: title.to_string(),
        description: description.to_string(),
        min_sample,
        total,
        truncated,
        max_entries: MAX_DISCOVERY_ENTRIES as i64,
        entries,
    }
}

#[allow(dead_code)]
pub(super) fn build_discoveries(library: &CreatorLibrary) -> CreatorDiscoveryResponse {
    let profiles: Vec<DiscoveryProfile> = all_creator_ids(library)
        .into_iter()
        .filter_map(|creator_id| discovery_profile(library, creator_id))
        .collect();
    let rated_ids: HashSet<i64> = library.ratings.keys().copied().collect();
    let with_metadata = rated_ids
        .iter()
        .filter(|id| library.metadata_issues.contains(id))
        .count() as i64;
    let coverage = CreatorDiscoveryCoverage {
        rated_issues_total: rated_ids.len() as i64,
        rated_issues_with_creator_metadata: with_metadata,
        ratings_complete: with_metadata >= rated_ids.len() as i64,
    };
    build_discovery_response(profiles, coverage)
}

pub(super) fn build_discovery_response(
    profiles: Vec<DiscoveryProfile>,
    coverage: CreatorDiscoveryCoverage,
) -> CreatorDiscoveryResponse {
    let mut consistently_loved: Vec<(f64, f64, i64, String, CreatorDiscoveryEntry)> = Vec::new();
    let mut polarizing: Vec<(f64, f64, i64, String, CreatorDiscoveryEntry)> = Vec::new();
    let mut most_read: Vec<(i64, f64, String, CreatorDiscoveryEntry)> = Vec::new();
    let mut top_rate: Vec<(f64, i64, f64, String, CreatorDiscoveryEntry)> = Vec::new();
    let mut small_sample: Vec<(f64, i64, String, CreatorDiscoveryEntry)> = Vec::new();
    let mut loved_unread: Vec<(i64, f64, i64, String, CreatorDiscoveryEntry)> = Vec::new();
    let mut trend: Vec<(f64, usize, String, CreatorDiscoveryEntry)> = Vec::new();

    for profile in &profiles {
        let average = profile.average_rating.unwrap_or(0.0);
        let stddev = profile.rating_stddev.unwrap_or(0.0);
        let spread = profile.rating_spread.unwrap_or(0.0);
        let top = profile.top_rating_rate.unwrap_or(0.0);
        let count = profile.rated_issue_count;

        if count >= MIN_RATED_FOR_RELIABLE as i64 && average >= 4.0 && stddev <= 0.5 {
            let entry = discovery_entry(
                profile,
                vec![
                    reason("average_rating", "average rating", average, 4.0, "gte"),
                    reason(
                        "rating_stddev",
                        "rating standard deviation",
                        stddev,
                        0.5,
                        "lte",
                    ),
                    reason(
                        "rated_issue_count",
                        "rated issues",
                        count as f64,
                        5.0,
                        "gte",
                    ),
                ],
            );
            consistently_loved.push((-average, stddev, -count, profile.key.clone(), entry));
        }
        if count >= MIN_RATED_FOR_RELIABLE as i64 && spread >= 2.0 {
            let entry = discovery_entry(
                profile,
                vec![
                    reason("rating_spread", "rating spread", spread, 2.0, "gte"),
                    reason(
                        "rated_issue_count",
                        "rated issues",
                        count as f64,
                        5.0,
                        "gte",
                    ),
                ],
            );
            polarizing.push((-stddev, -spread, -count, profile.key.clone(), entry));
        }
        if count >= 1 {
            let entry = discovery_entry(
                profile,
                vec![reason(
                    "rated_issue_count",
                    "rated issues",
                    count as f64,
                    1.0,
                    "gte",
                )],
            );
            most_read.push((-count, -average, profile.key.clone(), entry));
        }
        if count >= MIN_RATED_FOR_RELIABLE as i64 && top >= 0.6 {
            let entry = discovery_entry(
                profile,
                vec![
                    reason("top_rating_rate", "top-rating rate", top, 0.6, "gte"),
                    reason(
                        "rated_issue_count",
                        "rated issues",
                        count as f64,
                        5.0,
                        "gte",
                    ),
                ],
            );
            top_rate.push((-top, -count, -average, profile.key.clone(), entry));
        }
        if (1..=(MIN_RATED_FOR_RELIABLE - 1) as i64).contains(&count) && average >= 4.0 {
            let entry = discovery_entry(
                profile,
                vec![
                    reason("average_rating", "average rating", average, 4.0, "gte"),
                    reason(
                        "rated_issue_count",
                        "rated issues",
                        count as f64,
                        4.0,
                        "lte",
                    ),
                ],
            );
            small_sample.push((-average, -count, profile.key.clone(), entry));
        }
        if count >= 1 && profile.unread_issue_count >= 1 && average >= 4.0 {
            let entry = discovery_entry(
                profile,
                vec![
                    reason("average_rating", "average rating", average, 4.0, "gte"),
                    reason(
                        "unread_issue_count",
                        "unread issues",
                        profile.unread_issue_count as f64,
                        1.0,
                        "gte",
                    ),
                ],
            );
            loved_unread.push((
                -profile.unread_issue_count,
                -average,
                -count,
                profile.key.clone(),
                entry,
            ));
        }
        if profile.trend_sample_count as usize >= TREND_MIN_SAMPLE {
            if let (Some(earlier_average), Some(recent_average)) = (
                profile.trend_earlier_average,
                profile.trend_recent_average,
            ) {
                let delta = round2(recent_average - earlier_average);
                if delta.abs() >= TREND_MIN_DELTA {
                    let mut entry = discovery_entry(
                        profile,
                        vec![
                            reason(
                                "trend_delta",
                                "change in average",
                                delta.abs(),
                                TREND_MIN_DELTA,
                                "gte",
                            ),
                            reason(
                                "trend_sample_count",
                                "dated rated issues",
                                profile.trend_sample_count as f64,
                                TREND_MIN_SAMPLE as f64,
                                "gte",
                            ),
                        ],
                    );
                    entry.trend_direction =
                        Some(if delta > 0.0 { "warmed" } else { "cooled" }.to_string());
                    entry.earlier_average_rating = Some(earlier_average);
                    entry.recent_average_rating = Some(recent_average);
                    entry.trend_delta = Some(delta);
                    entry.trend_sample_count = profile.trend_sample_count;
                    trend.push((
                        -delta.abs(),
                        profile.trend_sample_count as usize,
                        profile.key.clone(),
                        entry,
                    ));
                }
            }
        }
    }

    let finish4 = |mut rows: Vec<(f64, f64, i64, String, CreatorDiscoveryEntry)>| {
        rows.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(Ordering::Equal)
                .then(a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal))
                .then(a.2.cmp(&b.2))
                .then(a.3.cmp(&b.3))
        });
        rows.into_iter().map(|row| row.4).collect::<Vec<_>>()
    };
    let consistently_loved = finish4(consistently_loved);
    let polarizing = finish4(polarizing);

    most_read.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal))
            .then(a.2.cmp(&b.2))
    });
    let most_read: Vec<CreatorDiscoveryEntry> = most_read.into_iter().map(|row| row.3).collect();

    top_rate.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(Ordering::Equal)
            .then(a.1.cmp(&b.1))
            .then(a.2.partial_cmp(&b.2).unwrap_or(Ordering::Equal))
            .then(a.3.cmp(&b.3))
    });
    let top_rate: Vec<CreatorDiscoveryEntry> = top_rate.into_iter().map(|row| row.4).collect();

    small_sample.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(Ordering::Equal)
            .then(a.1.cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    let small_sample: Vec<CreatorDiscoveryEntry> =
        small_sample.into_iter().map(|row| row.3).collect();

    loved_unread.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(&b.3))
    });
    let loved_unread: Vec<CreatorDiscoveryEntry> =
        loved_unread.into_iter().map(|row| row.4).collect();

    trend.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(Ordering::Equal)
            .then(b.1.cmp(&a.1))
            .then(a.2.cmp(&b.2))
    });
    let trend: Vec<CreatorDiscoveryEntry> = trend.into_iter().map(|row| row.3).collect();

    CreatorDiscoveryResponse {
        views: vec![
            discovery_view("consistently_loved", "Most consistently loved", "High personal average with at least 5 rated issues and a standard deviation of 0.5 or less.", 5, consistently_loved),
            discovery_view("polarizing", "Most polarizing", "At least 5 rated issues with a spread of 2.0 or more between the lowest and highest rating.", 5, polarizing),
            discovery_view("most_read", "Most read", "Creators with the largest rated sample in your library.", 1, most_read),
            discovery_view("highest_top_rating_rate", "Highest top-rating rate", "At least 5 rated issues with 60% or more at the top of your scale.", 5, top_rate),
            discovery_view("great_average_small_sample", "Great average, small sample", "An average of 4.0 or more from 4 rated issues or fewer — promising, but not yet proven.", 1, small_sample),
            discovery_view("loved_with_unread", "Loved creators with unread work", "An average of 4.0 or more with unread issues still in your pile.", 1, loved_unread),
            discovery_view("moved_over_time", "Warmed to / cooled on", "At least 6 dated ratings where the recent half averages 0.5 or more away from the earlier half.", 6, trend),
        ],
        coverage,
        minimum_reliable_sample: MIN_RATED_FOR_RELIABLE as i64,
        max_entries_per_view: MAX_DISCOVERY_ENTRIES as i64,
    }
}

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
    let mut connection = crate::creators_v2::checkout(state).await?;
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
