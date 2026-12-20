//! Durable event-link coverage for the Activity page (#7587).
//!
//! The backfill test executes the real backfill section of the migration file,
//! so the SQL under test is the SQL that ships. The parity test runs the
//! pre-#7587 JSON-join query and the column query side by side on one fixture.

use super::tests::{seeded_state, PRODUCTION_SEQUENCE};
use super::ACTIVITY_PAGE_SQL;
use crate::{auth::AuthenticatedUser, db};
use chrono::{DateTime, Utc};
use tokio_postgres::Client;

/// The Activity page SQL exactly as it shipped before #7587. Kept here only as
/// the parity oracle; production reads the durable link columns.
const LEGACY_ACTIVITY_PAGE_SQL: &str = r#"
WITH rating_pairs AS (
    SELECT DISTINCT ON (receipt.id) receipt.id AS receipt_id, dice.id AS dice_id
      FROM events receipt
      JOIN events dice
        ON dice.user_id = receipt.user_id
       AND dice.type = 'rate'
       AND dice.issue_id = receipt.issue_id
       AND dice.thread_id IS NOT NULL
       AND dice.context->>'dice_command_key' LIKE 'roll-rating-%'
       AND 'roll-rating-' || dice.thread_id || '-' || (receipt.context->>'issue_command_key')
           = dice.context->>'dice_command_key'
     WHERE receipt.user_id = $1
       AND receipt.type IN ('rate', 'issue_command', 'issue_unread')
       AND receipt.issue_id IS NOT NULL
       AND receipt.context->>'issue_command_key' IS NOT NULL
     ORDER BY receipt.id, dice.id
),
snooze_rolls AS (
    SELECT DISTINCT ON (snooze.id) snooze.id AS snooze_id, roll.id AS roll_id
      FROM events snooze
      JOIN events roll
        ON roll.user_id = snooze.user_id
       AND roll.timestamp <= snooze.timestamp
       AND roll.type = 'roll'
       AND roll.context->>'roll_offer_key' IS NOT NULL
       AND (roll.context->>'roll_offer_key') || '-snooze'
           = snooze.context->>'dice_command_key'
     WHERE snooze.user_id = $1
       AND snooze.type = 'snooze'
       AND snooze.context->>'dice_command_key' LIKE '%-snooze'
     ORDER BY snooze.id, roll.timestamp DESC, roll.id DESC
),
primaries AS (
    SELECT e.id, e.type, e.timestamp, e.die, e.die_after, e.rating, e.issue_id,
           e.issue_number, COALESCE(e.thread_id, e.selected_thread_id) AS thread_id,
           e.context, rp.dice_id AS rating_dice_id,
           sr.roll_id AS linked_roll_id
      FROM events e
      LEFT JOIN threads t ON t.id = COALESCE(e.thread_id, e.selected_thread_id)
      LEFT JOIN rating_pairs rp ON rp.receipt_id = e.id
      LEFT JOIN snooze_rolls sr ON sr.snooze_id = e.id
      LEFT JOIN rating_pairs dice ON dice.dice_id = e.id
     WHERE e.user_id = $1
       AND e.type <> 'reading_mode'
       AND dice.dice_id IS NULL
       AND NOT EXISTS (SELECT 1 FROM snooze_rolls sr2 WHERE sr2.roll_id = e.id)
       AND ($2::timestamptz IS NULL OR (e.timestamp, e.id) >= ($2::timestamptz, $3::int))
       AND ($5::text IS NULL
            OR strpos(lower(coalesce(t.title, '')), lower($5)) > 0
            OR strpos(lower(coalesce(e.issue_number, '')), lower($5)) > 0
            OR strpos(lower(CASE WHEN rp.receipt_id IS NOT NULL THEN 'rate' ELSE e.type END),
                      lower($5)) > 0
            OR strpos(lower(CASE CASE WHEN rp.receipt_id IS NOT NULL THEN 'rate' ELSE e.type END
                    WHEN 'roll' THEN 'Rolled'
                    WHEN 'snooze' THEN 'Snoozed'
                    WHEN 'unsnooze' THEN 'Unsnoozed'
                    WHEN 'rate' THEN 'Rated'
                    WHEN 'manual_die' THEN 'Set die'
                    WHEN 'reset_dice' THEN 'Reset die'
                    WHEN 'dismiss' THEN 'Dismissed the roll'
                    WHEN 'undo' THEN 'Restored'
                    WHEN 'rolled_but_skipped' THEN 'Skipped'
                    WHEN 'issue_read' THEN 'Marked read'
                    WHEN 'issue_command' THEN 'Logged issue action'
                    WHEN 'issue_unread' THEN 'Marked unread'
                    ELSE e.type
                END), lower($5)) > 0
            OR (sr.roll_id IS NOT NULL AND strpos('rolled', lower($5)) > 0))
       AND ($6::text IS NULL OR strpos(lower(coalesce(t.title, '')), lower($6)) > 0)
       AND ($8::text::date IS NULL
            OR e.timestamp >= ((($8::text::date)::timestamp) AT TIME ZONE $10))
       AND ($9::text::date IS NULL
            OR e.timestamp < (((($9::text::date + 1)::timestamp)) AT TIME ZONE $10))
       AND ($7::text IS NULL
            OR CASE WHEN rp.receipt_id IS NOT NULL THEN 'rate' ELSE e.type END = $7
            OR ($7 = 'roll' AND sr.roll_id IS NOT NULL))
     ORDER BY e.timestamp ASC, e.id ASC
     LIMIT $4
)
SELECT p.id, p.type,
       to_char(p.timestamp AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
       (extract(epoch FROM p.timestamp) * 1000000)::bigint,
       p.die, p.die_after, p.rating, p.issue_id, p.issue_number, p.thread_id, pt.title,
       d.die, d.die_after, d.rating,
       r.id, r.type,
       to_char(r.timestamp AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
       r.die, r.die_after, r.rating, r.issue_id, r.issue_number,
       COALESCE(r.thread_id, r.selected_thread_id), rt.title,
       ($7::text IS NULL
        OR (CASE WHEN p.rating_dice_id IS NOT NULL THEN 'rate' ELSE p.type END) = $7),
       ($7::text IS NULL OR ($7 = 'roll' AND p.linked_roll_id IS NOT NULL))
  FROM primaries p
  LEFT JOIN threads pt ON pt.id = p.thread_id
  LEFT JOIN events d ON d.id = p.rating_dice_id
  LEFT JOIN events r ON r.id = p.linked_roll_id
  LEFT JOIN threads rt ON rt.id = COALESCE(r.thread_id, r.selected_thread_id)
 ORDER BY p.timestamp ASC, p.id ASC
"#;

/// The migration that ships the columns and the one-time backfill.
const EVENT_LINKS_MIGRATION: &str =
    include_str!("../../../migrate/migrations/U1797790838__event_links.sql");

/// Everything after the marker is the backfill statement, run verbatim by the
/// tests below exactly as the migration runner runs it.
fn backfill_sql() -> &'static str {
    EVENT_LINKS_MIGRATION
        .split("-- event-links: backfill")
        .nth(1)
        .expect("migration carries an event-links backfill section")
}

type Page<'a> = (
    i64,
    Option<(DateTime<Utc>, i32)>,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    Option<(&'a str, &'a str)>,
);

/// One page as `to_jsonb(row)::text`, so two SQL texts compare byte for byte
/// without depending on the Rust row decoding of either.
async fn page_rows(
    connection: &Client,
    sql: &str,
    (limit, after, search, series, kind, dates): Page<'_>,
) -> Vec<String> {
    let (after_timestamp, after_id) = match after {
        Some((timestamp, id)) => (Some(timestamp), Some(id)),
        None => (None, None),
    };
    let (date_from, date_to) = match dates {
        Some((from, to)) => (Some(from), Some(to)),
        None => (None, None),
    };
    let timezone = "America/Chicago";
    connection
        .query(
            &format!("SELECT to_jsonb(page_row)::text FROM ({sql}) page_row"),
            &[
                &1i32,
                &after_timestamp,
                &after_id,
                &limit,
                &search,
                &series,
                &kind,
                &date_from,
                &date_to,
                &timezone,
            ],
        )
        .await
        .expect("activity page query")
        .into_iter()
        .map(|row| row.get(0))
        .collect()
}

async fn link(connection: &Client, id: i32, column: &str) -> Option<i32> {
    connection
        .query_one(&format!("SELECT {column} FROM events WHERE id=$1"), &[&id])
        .await
        .expect("event row")
        .get(0)
}

#[tokio::test]
async fn activity_page_matches_the_legacy_json_join_under_every_filter() {
    let (state, _db) = seeded_state(PRODUCTION_SEQUENCE).await;
    let connection = db::checkout(&state).await.expect("test connection");
    let cursor = Some((
        DateTime::parse_from_rfc3339("2026-11-08T15:46:25.515Z")
            .unwrap()
            .with_timezone(&Utc),
        1050512,
    ));
    let day = Some(("2026-11-08", "2026-11-08"));
    let cases: Vec<Page<'_>> = vec![
        (100, None, None, None, None, None),
        (2, None, None, None, None, None),
        (3, cursor, None, None, None, None),
        (100, None, Some("roll"), None, None, None),
        (100, None, Some("Rated"), None, None, None),
        (100, None, Some("Snoozed"), None, None, None),
        (100, None, None, Some("saga"), None, None),
        (100, None, None, None, Some("rate"), None),
        (100, None, None, None, Some("roll"), None),
        (100, None, None, None, Some("snooze"), None),
        (100, None, None, None, None, day),
        (100, None, Some("Saga"), None, Some("snooze"), None),
    ];
    for case in cases {
        let legacy = page_rows(&connection, LEGACY_ACTIVITY_PAGE_SQL, case).await;
        let current = page_rows(&connection, ACTIVITY_PAGE_SQL, case).await;
        assert_eq!(legacy, current, "page diverged for {case:?}");
        assert!(!current.is_empty(), "fixture must exercise {case:?}");
    }
}

#[tokio::test]
async fn backfill_copies_the_legacy_matching_rules_and_is_rerunnable() {
    let (state, _db) = seeded_state(
        r#"
        INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2');
        INSERT INTO threads (id, user_id, title, issues_remaining, status, queue_position, total_issues, reading_progress) VALUES (10, 1, 'Saga', 3, 'active', 1, 12, '25%'), (11, 1, 'Paper Girls', 3, 'active', 2, 12, '25%');
        -- The events below carry issue_id 100/101, so the issue parents must
        -- exist first (fk_events_issue_id).
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES (100, 10, '1', 'read', now(), 1), (101, 11, '1', 'read', now(), 1);
        -- Snooze 10 matches offer-tie. Candidates: 19 (older), 20 and 21 (same
        -- timestamp; the DISTINCT ON tie-break takes the highest id), 22 (after
        -- the snooze: excluded), 23 (same key, other owner: excluded).
        -- Snooze 11 has no roll; snooze 12 only has a later roll.
        INSERT INTO events (id, type, timestamp, user_id, context) VALUES
            (10, 'snooze', '2026-11-08 16:00:00+00', 1, '{"dice_command_key":"offer-tie-snooze"}'),
            (19, 'roll', '2026-11-08 15:58:00+00', 1, '{"roll_offer_key":"offer-tie"}'),
            (20, 'roll', '2026-11-08 15:59:00+00', 1, '{"roll_offer_key":"offer-tie"}'),
            (21, 'roll', '2026-11-08 15:59:00+00', 1, '{"roll_offer_key":"offer-tie"}'),
            (22, 'roll', '2026-11-08 16:01:00+00', 1, '{"roll_offer_key":"offer-tie"}'),
            (23, 'roll', '2026-11-08 15:59:30+00', 2, '{"roll_offer_key":"offer-tie"}'),
            (11, 'snooze', '2026-11-08 16:10:00+00', 1, '{"dice_command_key":"offer-gone-snooze"}'),
            (12, 'snooze', '2026-11-08 18:00:00+00', 1, '{"dice_command_key":"offer-late-snooze"}'),
            (24, 'roll', '2026-11-08 18:01:00+00', 1, '{"roll_offer_key":"offer-late"}');
        -- Receipt 30 matches dice 31. Dice 32 is a different command key, 33
        -- belongs to another issue, and receipt 34 has no dice step at all.
        INSERT INTO events (id, type, timestamp, user_id, thread_id, issue_id, context) VALUES
            (30, 'rate', '2026-11-08 17:00:00+00', 1, 10, 100, '{"issue_command_key":"cmd-a"}'),
            (31, 'rate', '2026-11-08 17:00:00.050+00', 1, 10, 100, '{"dice_command_key":"roll-rating-10-cmd-a"}'),
            (32, 'rate', '2026-11-08 17:00:00.060+00', 1, 10, 100, '{"dice_command_key":"roll-rating-10-cmd-b"}'),
            (33, 'rate', '2026-11-08 17:00:00.070+00', 1, 11, 101, '{"dice_command_key":"roll-rating-11-cmd-a"}'),
            (34, 'issue_command', '2026-11-08 17:05:00+00', 1, 10, 100, '{"issue_command_key":"cmd-c"}');
        "#,
    )
    .await;
    let connection = db::checkout(&state).await.expect("test connection");

    connection
        .batch_execute(backfill_sql())
        .await
        .expect("backfill");
    assert_eq!(
        link(&connection, 10, "linked_roll_event_id").await,
        Some(21)
    );
    assert_eq!(link(&connection, 11, "linked_roll_event_id").await, None);
    assert_eq!(link(&connection, 12, "linked_roll_event_id").await, None);
    assert_eq!(
        link(&connection, 30, "rating_dice_event_id").await,
        Some(31)
    );
    assert_eq!(link(&connection, 32, "rating_dice_event_id").await, None);
    assert_eq!(link(&connection, 34, "rating_dice_event_id").await, None);

    // The JSON-join page and the column page agree after the backfill: the
    // columns hold exactly the links the old rules found, nothing else.
    let case: Page<'_> = (100, None, None, None, None, None);
    let legacy = page_rows(&connection, LEGACY_ACTIVITY_PAGE_SQL, case).await;
    let current = page_rows(&connection, ACTIVITY_PAGE_SQL, case).await;
    assert_eq!(legacy, current);

    // Re-running the one-time statement changes nothing.
    connection
        .batch_execute(backfill_sql())
        .await
        .expect("rerun");
    assert_eq!(
        link(&connection, 10, "linked_roll_event_id").await,
        Some(21)
    );
    assert_eq!(
        link(&connection, 30, "rating_dice_event_id").await,
        Some(31)
    );
}

#[tokio::test]
async fn real_writers_set_links_and_a_deleted_roll_clears_the_snooze_link() {
    use crate::{
        issue_handler::read_rate_issue,
        issue_service::IssueReadRateRequest,
        roll_offer::{offer, RollOfferRequest},
    };
    use axum::{extract::Path, extract::State, Json};

    let (state, _db) = seeded_state(
        r#"
        INSERT INTO users (id, username) VALUES (1, 'reader-1');
        INSERT INTO sessions (id, user_id, start_die) VALUES (1, 1, 6);
        INSERT INTO threads
            (id, user_id, title, issues_remaining, status,
             queue_position, total_issues, reading_progress)
        VALUES (10, 1, 'First', 1, 'active', 1, 1, '0%'),
               (20, 1, 'Second', 1, 'active', 2, 1, '0%'),
               (30, 1, 'Third', 1, 'active', 3, 1, '0%');
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (100, 10, '1', 'unread', now(), 1),
               (200, 20, '1', 'unread', now(), 1),
               (300, 30, '1', 'unread', now(), 1);
        UPDATE threads t SET next_unread_issue_id = i.id
        FROM issues i WHERE i.thread_id = t.id;
        "#,
    )
    .await;
    let owner = AuthenticatedUser::for_test(1);
    let Json(first) = offer(
        State(state.clone()),
        owner,
        Json(RollOfferRequest {
            timezone: None,
            snoozed_thread_ids: vec![],
            idempotency_key: "links-first-offer".into(),
            expected_pending_thread_id: None,
        }),
    )
    .await
    .expect("first roll");
    let Json(second) = offer(
        State(state.clone()),
        owner,
        Json(RollOfferRequest {
            timezone: None,
            snoozed_thread_ids: vec![],
            idempotency_key: "links-second-offer".into(),
            expected_pending_thread_id: Some(first.thread_id),
        }),
    )
    .await
    .expect("reroll");
    let connection = db::checkout(&state).await.expect("test connection");
    let offer_roll: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE type='roll' AND user_id=1
               AND context->>'roll_offer_key'='links-second-offer'",
            &[],
        )
        .await
        .expect("offer roll")
        .get(0);
    let snooze_id: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE type='snooze' AND user_id=1 ORDER BY id DESC LIMIT 1",
            &[],
        )
        .await
        .expect("snooze")
        .get(0);
    assert_eq!(
        link(&connection, snooze_id, "linked_roll_event_id").await,
        Some(offer_roll)
    );

    let issue_id = second.issue_id.expect("rolled issue");
    let Json(receipt) = read_rate_issue(
        State(state.clone()),
        owner,
        Path(issue_id),
        Json(IssueReadRateRequest {
            status: Some("read".into()),
            rating: Some(3.0),
            issue_number_alias: None,
            idempotency_key: "links-roll-rating".into(),
            source: Some("roll_offer".into()),
        }),
    )
    .await
    .expect("rate offered comic");
    assert!(receipt.rating_event_created);
    let dice_id: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE context->>'dice_command_key'=$1",
            &[&format!(
                "roll-rating-{}-links-roll-rating",
                second.thread_id
            )],
        )
        .await
        .expect("dice step")
        .get(0);
    let receipt_id: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE context->>'issue_command_key'='links-roll-rating'",
            &[],
        )
        .await
        .expect("rating receipt")
        .get(0);
    assert_eq!(
        link(&connection, receipt_id, "rating_dice_event_id").await,
        Some(dice_id)
    );

    // A direct rating writes no dice step, so its receipt stays unlinked.
    let Json(direct) = read_rate_issue(
        State(state.clone()),
        owner,
        Path(first.issue_id.expect("snoozed issue")),
        Json(IssueReadRateRequest {
            status: Some("read".into()),
            rating: Some(4.0),
            issue_number_alias: None,
            idempotency_key: "links-direct-rating".into(),
            source: Some("direct".into()),
        }),
    )
    .await
    .expect("direct rating");
    assert!(direct.rating_event_created);
    let direct_id: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE context->>'issue_command_key'='links-direct-rating'",
            &[],
        )
        .await
        .expect("direct receipt")
        .get(0);
    assert_eq!(
        link(&connection, direct_id, "rating_dice_event_id").await,
        None
    );

    connection
        .execute("DELETE FROM events WHERE id=$1", &[&offer_roll])
        .await
        .expect("delete the linked offer roll");
    assert_eq!(
        link(&connection, snooze_id, "linked_roll_event_id").await,
        None
    );
}

/// The production baseline for this query was 410 ms, 408 ms of it the
/// snooze/roll JSON join over 370 snoozes and ~2,900 rolls. At this scale the
/// column joins must stay far below that; 150 ms leaves room for a loaded CI
/// box while still failing the old per-snooze scan of every roll.
#[tokio::test]
async fn activity_page_at_scale_does_not_scan_rolls_per_snooze() {
    let (state, _db) = seeded_state(
        r#"
        INSERT INTO users (id, username) VALUES (1, 'reader');
        INSERT INTO threads (id, user_id, title, issues_remaining, status, queue_position, total_issues, reading_progress) VALUES (10, 1, 'Saga', 3, 'active', 1, 12, '25%');
        INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id, context)
        SELECT 100000 + g, 'roll',
               '2026-11-01 00:00:00+00'::timestamptz + (g || ' seconds')::interval,
               1, 6, 6, 10, json_build_object('roll_offer_key', 'scale-offer-' || g)
          FROM generate_series(1, 3000) g;
        INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id,
                            linked_roll_event_id, context)
        SELECT 200000 + g, 'snooze',
               '2026-11-01 00:00:00+00'::timestamptz + (g || ' seconds')::interval,
               1, 6, 8, 10, 100000 + g,
               json_build_object('dice_command_key', 'scale-offer-' || g || '-snooze')
          FROM generate_series(1, 400) g;
        -- The bulk seed above bypasses autovacuum; without fresh statistics the
        -- planner estimates each CTE at one row and nested-loops the page over
        -- millions of join pairs. Analyze the fixture so the timing measures the
        -- query, not a stale estimate.
        ANALYZE events;
        "#,
    )
    .await;
    let connection = db::checkout(&state).await.expect("test connection");
    let after: Option<DateTime<Utc>> = None;
    let after_id: Option<i32> = None;
    let filter: Option<&str> = None;
    let rows = connection
        .query(
            &format!("EXPLAIN (ANALYZE, BUFFERS) {ACTIVITY_PAGE_SQL}"),
            &[
                &1i32, &after, &after_id, &100i64, &filter, &filter, &filter, &filter, &filter,
                &"UTC",
            ],
        )
        .await
        .expect("explain activity page");
    let plan: String = rows
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(plan.contains("CTE Scan on snooze_rolls"), "{plan}");
    assert!(plan.contains("CTE Scan on rating_pairs"), "{plan}");
    let execution = plan
        .lines()
        .find_map(|line| line.trim().strip_prefix("Execution Time: "))
        .and_then(|value| value.trim_end_matches(" ms").parse::<f64>().ok())
        .expect("execution time in plan");
    assert!(
        execution < 150.0,
        "activity page at 3000 rolls / 400 snoozes took {execution} ms: {plan}"
    );
}
