//! #8381 ranking parity: the discovery statement ranks creators in SQL and
//! returns only those a view shows. This seed has more eligible creators per
//! view than a view shows, many tied statistics and exact rounding ties, and
//! requires the response (entries, order, totals, truncation) to equal the
//! library path's.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use super::{
    discovery::{build_discoveries, build_discovery_response},
    discovery_loader::{load_discoveries, profile_from_row, response_from_ranked_rows},
    discovery_ranking::{half_even_sql, ranked_discovery_sql, DISCOVERY_VIEWS},
    keys_math::round_half_even,
    library::LibraryScope,
    library_load::load_library,
    CreatorDiscoveryCoverage,
};
use crate::test_support;
use serde_json::{json, Value};

const OWNER: i32 = 98383;
const THREAD: i32 = 983830;
const FIRST_ISSUE: i32 = 9838300;
const CREATORS: usize = 90;

/// Ratings by issue index. `None` is an unrated issue.
fn ratings() -> Vec<Option<f64>> {
    let mut all = Vec::new();
    // 0..10: loved. 10..18: split, low half first so trends move.
    all.extend([5.0, 5.0, 5.0, 5.0, 5.0, 5.0, 4.5, 4.5, 4.5, 4.5].map(Some));
    all.extend([1.0, 1.0, 1.0, 1.0, 5.0, 5.0, 5.0, 5.0].map(Some));
    // 18..28: fours with three fives, so eighths give exact rounding ties.
    all.extend([4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 4.0, 5.0, 5.0, 5.0].map(Some));
    // 28..34: high first, low last. 34..40: unrated.
    all.extend([5.0, 4.5, 4.0, 3.0, 2.5, 2.0].map(Some));
    all.extend([None; 6]);
    all
}

/// The issue indices one creator is credited on. Creators come in families so
/// that each view has more than ten eligible creators, and several repeat
/// another's set so that only the creator key breaks the tie.
fn issue_set(creator: usize) -> Vec<usize> {
    // Exact ties at two decimals: 33/8 = 4.125 and 35/8 = 4.375.
    if creator == 0 {
        return vec![18, 19, 20, 21, 22, 23, 24, 25];
    }
    if creator == 1 {
        return vec![18, 19, 20, 21, 22, 25, 26, 27];
    }
    let (start, len) = match creator % 4 {
        0 => (0, 10),
        1 => (10, 8),
        2 => (18, 16),
        _ => (0, 40),
    };
    let size = 1 + creator % 9;
    let shift = (creator / 12) % 3;
    let mut set: Vec<usize> = (0..size)
        .map(|step| start + (shift + step * (1 + creator % 3)) % len)
        .collect();
    if creator.is_multiple_of(5) {
        set.push(34 + creator % 6);
    }
    set.sort_unstable();
    set.dedup();
    set
}

#[tokio::test]
async fn discovery_ranking_in_sql_matches_the_library_ranking() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = crate::db::checkout(&state).await.expect("ranking connection");

    conn.batch_execute(
        "INSERT INTO users (id, username) VALUES (98383, 'discovery-ranking')
         ON CONFLICT (id) DO NOTHING;
         INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
         VALUES (983830, 98383, 'Ranking Series', 0, 1, 'active', 40)
         ON CONFLICT (id) DO NOTHING;",
    )
    .await
    .expect("seed base");

    for (index, rating) in ratings().into_iter().enumerate() {
        let issue_id = FIRST_ISSUE + index as i32;
        let status = if index.is_multiple_of(3) { "read" } else { "unread" };
        conn.execute(
            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
             VALUES ($1, $2, $3, $4, NOW(), $1)
             ON CONFLICT (id) DO NOTHING",
            &[&issue_id, &THREAD, &index.to_string(), &status],
        )
        .await
        .expect("seed issue");

        let credits: Vec<Value> = (0..CREATORS)
            .filter(|creator| issue_set(*creator).contains(&index))
            .map(|creator| {
                // Ids of different lengths, so that key order is text order.
                let id = creator as i64 + if creator.is_multiple_of(2) { 9_839_000 } else { 7 };
                json!({"id": id, "name": format!("Ranked {creator:02}"), "role": "writer"})
            })
            .collect();
        conn.execute(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ($1, 'comicvine', 'issue', $2, $3::text::json, NOW(), NOW())
             ON CONFLICT (id) DO UPDATE SET metadata_json = EXCLUDED.metadata_json, updated_at = NOW()",
            &[
                &issue_id,
                &issue_id.to_string(),
                &json!({ "creator_credits": credits }).to_string(),
            ],
        )
        .await
        .expect("seed identity");
        conn.execute(
            "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at)
             VALUES ($1, $1, 'confirmed', NOW(), NOW())
             ON CONFLICT (issue_id, external_identity_id) DO NOTHING",
            &[&issue_id],
        )
        .await
        .expect("seed mapping");

        if let Some(rating) = rating {
            let timestamp: chrono::DateTime<chrono::Utc> =
                format!("2026-01-01T00:{index:02}:00Z")
                    .parse()
                    .expect("valid seed timestamp");
            conn.execute(
                "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id)
                 VALUES ('rate', $1, $2, $3, $4, $5)",
                &[&timestamp, &THREAD, &issue_id, &rating, &OWNER],
            )
            .await
            .expect("seed rating");
        }
    }
    drop(conn);

    let library = load_library(&state, OWNER, LibraryScope::Full, false)
        .await
        .expect("library load");
    let expected = build_discoveries(&library);
    let actual = load_discoveries(&state, OWNER)
        .await
        .expect("discovery load");
    assert_eq!(
        serde_json::to_value(&actual).expect("serialize actual"),
        serde_json::to_value(&expected).expect("serialize expected"),
        "ranking in SQL must not change the response"
    );
    for view in &actual.views {
        assert!(
            view.truncated && view.total > view.max_entries,
            "the seed must overfill {} ({} eligible)",
            view.mode,
            view.total
        );
    }
}

#[tokio::test]
async fn half_even_sql_rounds_like_round_half_even() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let conn = crate::db::checkout(&state).await.expect("rounding connection");
    // Exact ties (eighths), near ties that a 15-digit cast would misread
    // (1.005, 2.675), thirds, and both sides of the scale switch at 1.
    let values = [
        0.0, 0.005, 0.125, 0.375, 0.4999999999999999, 0.5, 0.625, 2.0 / 3.0, 0.9995, 1.0, 1.005,
        std::f64::consts::SQRT_2, 2.5, 2.675, 4.125, 4.135, 4.375, 4.625, 5.0, 10.0,
    ];
    for (places, factor) in [(2, 100u32), (3, 1000u32)] {
        let sql = format!(
            "SELECT {} FROM (SELECT $1::double precision AS v) input",
            half_even_sql("v", factor)
        );
        for value in values {
            let actual: i64 = conn
                .query_one(sql.as_str(), &[&value])
                .await
                .expect("round in SQL")
                .get(0);
            let expected = (round_half_even(value, places) * f64::from(factor)).round() as i64;
            assert_eq!(actual, expected, "{value} at {places} places");
        }
    }
}

/// One synthetic statistics row. The values need not be consistent with each
/// other: SQL and Rust only compare them, which lets each row be eligible for
/// one view, so that no other view can rescue a row SQL ranked wrongly.
#[derive(Clone)]
struct Stat {
    id: i64,
    count: i64,
    average: f64,
    stddev: f64,
    min: f64,
    max: f64,
    top: i64,
    unread: i64,
    trend: i64,
    earlier: f64,
    recent: f64,
}

/// A row that only "most read" accepts.
fn plain(id: i64) -> Stat {
    Stat {
        id,
        count: 3,
        average: 2.0,
        stddev: 1.0,
        min: 2.0,
        max: 2.0,
        top: 0,
        unread: 0,
        trend: 0,
        earlier: 0.0,
        recent: 0.0,
    }
}

/// Rows that compete in `view`. Each key is drawn from a few values, so ties
/// reach every sort key, and some values sit just outside eligibility.
fn family(view: usize) -> Vec<Stat> {
    fn pick<T: Copy>(values: &[T], seed: usize) -> T {
        values[seed % values.len()]
    }
    let mut rows: Vec<Stat> = (0..60usize)
        .map(|n| {
            // Ids of different lengths, so that key order is text order.
            let id = if n.is_multiple_of(2) { 9_839_000 + n } else { 37 * n + 5 } as i64;
            let (a, b, c) = (n * 7 + n / 5, n * 11 + n / 3, n * 13 + n / 7);
            let mut row = plain(id);
            match view {
                0 => {
                    row.count = pick(&[5, 6, 8], a);
                    row.average = pick(&[4.0, 4.125, 4.135, 4.5, 3.99], b);
                    row.stddev = pick(&[0.0, 0.25, 0.375, 0.5, 0.51], c);
                }
                1 => {
                    row.count = pick(&[5, 6, 8], a);
                    row.stddev = pick(&[1.0, 1.375, 1.5, 2.0], b);
                    row.min = 1.0;
                    row.max = pick(&[3.0, 3.5, 5.0, 2.9], c);
                }
                2 => {
                    row.count = pick(&[1, 2, 3, 4, 5, 6], a);
                    row.average = pick(&[1.0, 2.125, 2.135, 3.0], b);
                }
                3 => {
                    row.count = pick(&[5, 8, 10], a);
                    row.top = pick(&[3, 5, 6, 8, 10, 2], b).min(row.count);
                    row.average = pick(&[2.0, 2.125, 3.0], c);
                }
                4 => {
                    row.count = pick(&[1, 2, 3, 4, 5], a);
                    row.average = pick(&[4.0, 4.5, 3.9], b);
                }
                5 => {
                    row.count = pick(&[5, 7, 9], a);
                    row.average = pick(&[4.0, 4.375, 5.0], b);
                    row.unread = pick(&[0, 1, 2, 3, 4], c);
                }
                _ => {
                    row.trend = pick(&[5, 6, 7, 9], a);
                    row.earlier = pick(&[1.0, 2.0, 2.125, 3.0], b);
                    row.recent = pick(&[1.5, 2.5, 2.625, 3.5, 1.0], c);
                }
            }
            row
        })
        .collect();
    // Ten rows with far more ratings fill "most read", so that only `view`
    // itself can bring one of its rows back. "Most read" has no such guard.
    if view != 2 {
        rows.extend((0..10).map(|n| Stat {
            count: 1000,
            average: 1.0,
            ..plain(5_000_000 + n)
        }));
    }
    rows
}

fn statistics_sql(rows: &[Stat]) -> String {
    let values = rows
        .iter()
        .map(|row| {
            let half = row.trend / 2;
            let rest = row.trend - half;
            format!(
                "({}::bigint, 'Synthetic {}'::text, ARRAY['writer']::text[], {}::bigint,
                  {:?}::double precision, {:?}::double precision, {:?}::double precision,
                  {:?}::double precision, {:?}::double precision, {}::bigint, {}::bigint,
                  0::bigint, {}::bigint, {:?}::double precision, {half}::bigint,
                  {:?}::double precision, {rest}::bigint)",
                row.id,
                row.id,
                row.count,
                row.average * row.count as f64,
                row.average,
                row.stddev,
                row.min,
                row.max,
                row.top,
                row.unread,
                row.trend,
                row.earlier * half as f64,
                row.recent * rest as f64,
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "SELECT * FROM (VALUES {values}) AS synthetic(creator_id, display_name, roles,
             rated_count, rating_sum, median_rating, rating_stddev, min_rating, max_rating,
             top_count, unread_count, read_unrated_count, trend_count, earlier_sum,
             earlier_count, recent_sum, recent_count)"
    )
}

#[tokio::test]
async fn each_view_keeps_the_rows_the_library_ranking_would_show() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let conn = crate::db::checkout(&state).await.expect("synthetic connection");
    let coverage = || CreatorDiscoveryCoverage {
        rated_issues_total: 0,
        rated_issues_with_creator_metadata: 0,
        ratings_complete: true,
    };

    for view in 0..DISCOVERY_VIEWS {
        let statistics = statistics_sql(&family(view));
        let every_row = conn
            .query(statistics.as_str(), &[])
            .await
            .expect("every row");
        let ranked = conn
            .query(ranked_discovery_sql(&statistics).as_str(), &[])
            .await
            .expect("ranked rows");
        let expected = build_discovery_response(
            every_row.iter().map(profile_from_row).collect(),
            coverage(),
        );
        assert!(
            expected.views[view].truncated,
            "view {view} needs more eligible rows than it shows"
        );
        assert!(
            ranked.len() < every_row.len(),
            "view {view} must return fewer rows than it ranked"
        );
        let actual = response_from_ranked_rows(&ranked, coverage());
        assert_eq!(
            serde_json::to_value(&actual).expect("serialize actual"),
            serde_json::to_value(&expected).expect("serialize expected"),
            "view {view}"
        );
    }
}
