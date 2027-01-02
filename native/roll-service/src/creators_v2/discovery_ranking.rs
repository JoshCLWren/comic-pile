//! Bounds the discovery read (#8381). The statistics statement yields one row
//! per rated creator; this wrapper ranks those rows for the seven views inside
//! PostgreSQL and returns only creators some view shows, plus each view's full
//! eligible count. At most `7 * MAX_DISCOVERY_ENTRIES` rows cross the wire.
//!
//! The eligibility rules and sort keys repeat `build_discovery_response`,
//! which still builds the response from the returned rows. A change to either
//! must be made in both; `discovery_ranking_parity` compares them.

use super::*;

/// Views in `build_discovery_response` order.
pub(super) const DISCOVERY_VIEWS: usize = 7;

/// SQL for `round_half_even(value, places) * factor` as an exact integer, for
/// a non-negative `value` below 2048. Multiplying a double by a power of two
/// is exact, so `value * scale` recovers its exact binary value, which a plain
/// `::numeric` cast (15 significant digits) does not.
pub(super) fn half_even_sql(value: &str, factor: u32) -> String {
    let scale = format!(
        "(CASE WHEN ({value}) < 1 THEN 4611686018427387904 ELSE 4503599627370496 END)"
    );
    let exact = format!("((({value}) * {scale}::double precision)::bigint::numeric * {factor})");
    let quotient = format!("div({exact}, {scale}::numeric)");
    let twice_rest = format!("(2 * mod({exact}, {scale}::numeric))");
    format!(
        "({quotient} + CASE WHEN {twice_rest} > {scale}
              OR ({twice_rest} = {scale} AND mod({quotient}, 2) = 1)
            THEN 1 ELSE 0 END)::bigint"
    )
}

/// Wrap the per-creator statistics statement: columns pass through in their
/// original order, followed by one eligible total per view.
pub(super) fn ranked_discovery_sql(statistics: &str) -> String {
    let average = half_even_sql("rating_sum / rated_count", 100);
    let stddev = half_even_sql("coalesce(rating_stddev, 0)", 100);
    let spread = half_even_sql("max_rating - min_rating", 100);
    let top = half_even_sql("top_count::double precision / rated_count", 1000);
    let earlier = half_even_sql("earlier_sum / nullif(earlier_count, 0)", 100);
    let recent = half_even_sql("recent_sum / nullif(recent_count, 0)", 100);
    let reliable = MIN_RATED_FOR_RELIABLE;
    let small = MIN_RATED_FOR_RELIABLE - 1;
    let shown = MAX_DISCOVERY_ENTRIES;
    let trend_sample = TREND_MIN_SAMPLE;
    let trend_delta = (TREND_MIN_DELTA * 100.0).round() as i64;

    let eligible = [
        format!("rated_count >= {reliable} AND avg2 >= 400 AND sd2 <= 50"),
        format!("rated_count >= {reliable} AND spread2 >= 200"),
        "rated_count >= 1".to_string(),
        format!("rated_count >= {reliable} AND top3 >= 600"),
        format!("rated_count BETWEEN 1 AND {small} AND avg2 >= 400"),
        "rated_count >= 1 AND unread_count >= 1 AND avg2 >= 400".to_string(),
        format!("trend_count >= {trend_sample} AND coalesce(delta2, 0) >= {trend_delta}"),
    ];
    // Every ordering ends on the creator key, compared as text like Rust does.
    let order: [&str; DISCOVERY_VIEWS] = [
        "avg2 DESC, sd2, rated_count DESC",
        "sd2 DESC, spread2 DESC, rated_count DESC",
        "rated_count DESC, avg2 DESC",
        "top3 DESC, rated_count DESC, avg2 DESC",
        "avg2 DESC, rated_count DESC",
        "unread_count DESC, avg2 DESC, rated_count DESC",
        "delta2 DESC, trend_count DESC",
    ];
    let flags = eligible
        .iter()
        .enumerate()
        .map(|(view, rule)| format!("({rule}) AS e{view}"))
        .collect::<Vec<_>>()
        .join(", ");
    let ranks = order
        .iter()
        .enumerate()
        .map(|(view, keys)| {
            format!(
                "row_number() OVER (PARTITION BY e{view}
                     ORDER BY {keys}, creator_id::text COLLATE \"C\") AS r{view},
                 count(*) FILTER (WHERE e{view}) OVER () AS t{view}"
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let kept = (0..DISCOVERY_VIEWS)
        .map(|view| format!("(e{view} AND r{view} <= {shown})"))
        .collect::<Vec<_>>()
        .join(" OR ");
    let totals = (0..DISCOVERY_VIEWS)
        .map(|view| format!("t{view}"))
        .collect::<Vec<_>>()
        .join(", ");

    format!(
        "WITH statistics AS ({statistics}),
        keyed AS (
            SELECT statistics.*, {average} AS avg2, {stddev} AS sd2,
                   {spread} AS spread2, {top} AS top3,
                   abs({recent} - {earlier}) AS delta2
            FROM statistics),
        flagged AS (SELECT keyed.*, {flags} FROM keyed),
        ranked AS (SELECT flagged.*, {ranks} FROM flagged)
        SELECT creator_id, display_name, roles, rated_count, rating_sum, median_rating,
               rating_stddev, min_rating, max_rating, top_count, unread_count,
               read_unrated_count, trend_count, earlier_sum, earlier_count,
               recent_sum, recent_count, {totals}
        FROM ranked
        WHERE {kept}
        ORDER BY creator_id"
    )
}
