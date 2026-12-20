//! Owner-scoped activity history resource.
//!
//! `GET /api/v2/activity` is the native replacement for the legacy session-based
//! History read path. It returns one newest-first, owner-scoped activity stream
//! with stable cursor pagination. Events remain durable and are never rewritten;
//! reader-visible logical actions are derived at read time from durable command
//! linkage only — never from timestamp proximity.
//!
//! ## Logical actions and ordering
//!
//! Pagination walks *primary* events newest first, in `(timestamp, id)`
//! descending order, so the first page is today's activity rather than the
//! oldest row. Every owned event is a primary except the two durable command
//! companions below, which are emitted with (or folded into) the primary they
//! belong to:
//!
//! * **Roll offer after a snooze.** `POST /api/v2/roll/offer` writes the snooze
//!   (`context.dice_command_key = "<roll_offer_key>-snooze"`, `clock_timestamp()`)
//!   and the new offer (`context.roll_offer_key`, transaction `NOW()`) in one
//!   transaction, so the roll's timestamp can precede the snooze that caused it.
//!   The snooze is the primary; its roll is emitted directly after it.
//! * **Rating from a Roll offer.** The issue command row
//!   (`context.issue_command_key = K`) and its dice step
//!   (`context.dice_command_key = "roll-rating-<thread_id>-K"`) are one user
//!   action. The issue row is the primary and carries the dice step's die
//!   change; its displayed rating falls back to the dice step when an
//!   idempotent no-op receipt recorded none. Both raw rows stay in the
//!   database untouched.
//!
//! Records without these keys (legacy and pre-cutover rows) have no durable
//! linkage, so the deterministic fallback is the raw `(timestamp, id)`
//! descending order with every row shown on its own: nothing is merged or
//! reordered by guesswork.
//!
//! The cursor is `(primary timestamp, primary id, sub-position)` and the
//! stream order is `(timestamp, id)` descending with the sub-position ascending
//! inside one primary, so a page can end between a snooze and its roll without
//! omitting or repeating either.
//!
//! ## Reader filters
//!
//! `q`, `series`, `type`, `date_from`, `date_to` and `timezone` filter the
//! logical stream on the server. `q` is a literal, case-insensitive substring
//! over the primary action's series title, issue number and event type;
//! `series` narrows to a literal case-insensitive substring of the series
//! title. A companion is part of its primary's logical action and is emitted
//! with it, so filtering is decided on the primary event. `type` matches the
//! reader-visible action type: a coalesced rating counts as `rate` even when
//! its durable row is an idempotent `issue_command`, and a snooze's linked roll
//! counts as `roll` while the snooze row itself is suppressed. Date bounds are
//! inclusive reader-local calendar dates resolved through the supplied IANA
//! `timezone` (UTC by default), so midnight and DST stay on the reader's day.
//! Every filter is applied before the bounded page fetch and is carried by the
//! opaque cursor's primary, so combined filters keep stable chronology.
//!
//! ## Ownership
//!
//! Ownership is `events.user_id`. Migration `c44050000001` attributed every
//! historical session-linked row from `sessions.user_id`, and the
//! `trg_assign_event_owner` trigger attributes every new row (including legacy
//! session writers that pass only `session_id`). Rows left with a NULL owner are
//! the ones that migration deliberately quarantined because their references
//! disagree; owner-scoped history must never return them.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Query, State},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use utoipa_axum::router::OpenApiRouter;

/// Query contract for `GET /api/v2/activity`.
///
/// Filter fields are strings at the HTTP edge so malformed dates/types can be
/// rejected with an explicit 400 before any SQL is issued.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ActivityQuery {
    /// Maximum number of activity rows (1 to 100, default 50)
    limit: Option<i64>,
    /// Opaque continuation cursor from the previous page
    page_token: Option<String>,
    /// Legacy alias of `page_token` for clients that predate it; unpublished.
    #[param(ignore)]
    cursor: Option<String>,
    /// Case-insensitive literal text search over series, issue number and action type
    q: Option<String>,
    /// Case-insensitive literal series-title filter
    series: Option<String>,
    /// Reader-visible activity type filter
    #[serde(rename = "type")]
    #[param(value_type = Option<ActivityTypeFilter>)]
    event_type: Option<String>,
    /// Inclusive reader-local start date (YYYY-MM-DD)
    date_from: Option<String>,
    /// Inclusive reader-local end date (YYYY-MM-DD)
    date_to: Option<String>,
    /// IANA time zone used to resolve reader-local date bounds
    timezone: Option<String>,
}

/// Wire values of the reader-visible activity type filter.
///
/// Published as an OpenAPI enum so the generated TypeScript client gets a
/// literal union; a drift test keeps it in lockstep with `ACTIVITY_TYPES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActivityTypeFilter {
    Roll,
    Snooze,
    Unsnooze,
    Rate,
    ManualDie,
    ResetDice,
    Dismiss,
    Undo,
    RolledButSkipped,
    IssueRead,
    IssueCommand,
    IssueUnread,
}

/// Reader-visible action types the History filter may select.
///
/// Unknown values are rejected rather than silently returning an empty stream,
/// so a typo is distinguishable from a reader who genuinely has no such rows.
const ACTIVITY_TYPES: [&str; 12] = [
    "roll",
    "snooze",
    "unsnooze",
    "rate",
    "manual_die",
    "reset_dice",
    "dismiss",
    "undo",
    "rolled_but_skipped",
    "issue_read",
    "issue_command",
    "issue_unread",
];

const MAX_FILTER_LENGTH: usize = 200;

/// Validated, normalized reader filters passed to SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ActivityFilters {
    search: Option<String>,
    series: Option<String>,
    event_type: Option<String>,
    date_from: Option<String>,
    date_to: Option<String>,
    timezone: String,
}

impl Default for ActivityFilters {
    fn default() -> Self {
        Self {
            search: None,
            series: None,
            event_type: None,
            date_from: None,
            date_to: None,
            timezone: "UTC".to_string(),
        }
    }
}

impl ActivityFilters {
    fn parse(query: &ActivityQuery) -> Result<Self, ApiError> {
        let search = trimmed_filter(query.q.as_deref(), "q")?;
        let series = trimmed_filter(query.series.as_deref(), "series")?;
        let event_type = match query.event_type.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => {
                let value = raw.to_ascii_lowercase();
                if !ACTIVITY_TYPES.contains(&value.as_str()) {
                    return Err(ApiError::BadRequest(format!(
                        "Unknown activity type filter: {raw}"
                    )));
                }
                Some(value)
            }
        };
        let date_from = parse_date_filter(query.date_from.as_deref())?;
        let date_to = parse_date_filter(query.date_to.as_deref())?;
        if let (Some(from), Some(to)) = (&date_from, &date_to) {
            if from > to {
                return Err(ApiError::BadRequest(
                    "Activity date_from must not be after date_to".to_string(),
                ));
            }
        }
        let timezone = match query.timezone.as_deref().map(str::trim) {
            None | Some("") => "UTC".to_string(),
            Some(raw) => {
                if raw.len() > 64
                    || !raw
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '+' | '-'))
                {
                    return Err(ApiError::BadRequest(
                        "Invalid activity timezone".to_string(),
                    ));
                }
                raw.to_string()
            }
        };
        Ok(Self {
            search,
            series,
            event_type,
            date_from,
            date_to,
            timezone,
        })
    }
}

/// Trim a bounded substring filter; blank input means "no filter".
fn trimmed_filter(raw: Option<&str>, name: &str) -> Result<Option<String>, ApiError> {
    match raw.map(str::trim) {
        None | Some("") => Ok(None),
        Some(value) if value.chars().count() > MAX_FILTER_LENGTH => Err(ApiError::BadRequest(
            format!("Activity {name} filter is too long"),
        )),
        Some(value) => Ok(Some(value.to_string())),
    }
}

/// Accept only canonical `YYYY-MM-DD` reader-local dates.
fn parse_date_filter(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(value) = raw.map(str::trim) else {
        return Ok(None);
    };
    let bytes = value.as_bytes();
    let canonical = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit());
    let parsed = canonical
        .then(|| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok())
        .flatten()
        .ok_or_else(|| ApiError::BadRequest("Activity dates must be YYYY-MM-DD".to_string()))?;
    Ok(Some(parsed.format("%Y-%m-%d").to_string()))
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
struct ActivityItem {
    event_id: i32,
    #[serde(rename = "type")]
    event_type: String,
    timestamp: String,
    #[schema(required)]
    die_before: Option<i32>,
    #[schema(required)]
    die_after: Option<i32>,
    #[schema(required)]
    rating: Option<f64>,
    #[schema(required)]
    issue_id: Option<i32>,
    #[schema(required)]
    thread_id: Option<i32>,
    #[schema(required)]
    thread_title: Option<String>,
    #[schema(required)]
    issue_number: Option<String>,
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct ActivityResponse {
    activities: Vec<ActivityItem>,
    events: Vec<ActivityItem>,
    items: Vec<ActivityItem>,
    #[schema(required)]
    next_page_token: Option<String>,
    #[schema(required)]
    next_cursor: Option<String>,
}

const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 100;
/// Sub-position of a primary event and of the roll emitted after its snooze.
const SUB_PRIMARY: i16 = 0;
const SUB_LINKED_ROLL: i16 = 1;

/// Position of one logical item in the activity stream.
///
/// Field order is not stream order: the stream is newest first, so
/// [`stream_after`] is the only ordering comparator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StreamKey {
    micros: i64,
    id: i32,
    sub: i16,
}

fn bad_cursor() -> ApiError {
    ApiError::BadRequest("Invalid activity page token".to_string())
}

/// Decode a client-supplied page token, rejecting anything this endpoint did
/// not issue before it reaches SQL.
fn parse_cursor(token: &str) -> Result<StreamKey, ApiError> {
    let bytes = URL_SAFE_NO_PAD.decode(token).map_err(|_| bad_cursor())?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| bad_cursor())?;
    let object = value.as_object().ok_or_else(bad_cursor)?;
    if object.len() != 3 {
        return Err(bad_cursor());
    }
    let micros = object
        .get("t")
        .and_then(serde_json::Value::as_i64)
        .ok_or_else(bad_cursor)?;
    let id = object
        .get("id")
        .and_then(serde_json::Value::as_i64)
        .and_then(|id| i32::try_from(id).ok())
        .filter(|id| *id > 0)
        .ok_or_else(bad_cursor)?;
    let sub = object
        .get("s")
        .and_then(serde_json::Value::as_i64)
        .and_then(|sub| i16::try_from(sub).ok())
        .filter(|sub| *sub == SUB_PRIMARY || *sub == SUB_LINKED_ROLL)
        .ok_or_else(bad_cursor)?;
    DateTime::<Utc>::from_timestamp_micros(micros).ok_or_else(bad_cursor)?;
    Ok(StreamKey { micros, id, sub })
}

fn encode_cursor(key: StreamKey) -> String {
    let payload = json!({"t": key.micros, "id": key.id, "s": key.sub});
    URL_SAFE_NO_PAD.encode(payload.to_string())
}

/// One page of primary events with their durable companions resolved.
///
/// Rating and snooze pairs are resolved once in `rating_pairs` / `snooze_rolls`
/// and joined everywhere, so a companion is excluded from the primary stream
/// exactly when its primary emits it. This also yields a single reader-visible
/// type expression for `q` and `type`: a coalesced rating is `rate`, a snooze's
/// linked roll is emitted as a `roll` companion, and every other row keeps its
/// durable type.
const ACTIVITY_PAGE_SQL: &str = r#"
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
       -- Internal reading-mode storage events (#4350) are not activity.
       AND e.type <> 'reading_mode'
       AND dice.dice_id IS NULL
       -- A snoozed roll is emitted as the snooze's companion, never twice.
       AND NOT EXISTS (SELECT 1 FROM snooze_rolls sr2 WHERE sr2.roll_id = e.id)
       AND ($2::timestamptz IS NULL OR (e.timestamp, e.id) <= ($2::timestamptz, $3::int))
       -- `q` must match what the reader sees, not the durable row type: a
       -- coalesced rating is `rate`/`Rated`, and a snooze carries its `roll`
       -- companion. Labels mirror activityLabels.ts / activityHeadline.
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
       -- Type filtering happens before LIMIT: a bounded fetch of non-matching
       -- primaries would otherwise end the stream early. Both the reader-visible
       -- type and the snooze companion are tested here.
       AND ($7::text IS NULL
            OR CASE WHEN rp.receipt_id IS NOT NULL THEN 'rate' ELSE e.type END = $7
            OR ($7 = 'roll' AND sr.roll_id IS NOT NULL))
     ORDER BY e.timestamp DESC, e.id DESC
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
 ORDER BY p.timestamp DESC, p.id DESC
"#;

/// Turn one primary row into its logical items, in stream order.
fn logical_items(row: &tokio_postgres::Row) -> Vec<(StreamKey, ActivityItem)> {
    let id: i32 = row.get(0);
    let micros: i64 = row.get(3);
    let linked_die: Option<i32> = row.get(11);
    let linked_die_after: Option<i32> = row.get(12);
    // An idempotent no-op rating receipt records no rating of its own; the
    // linked dice step is the durable source of the reader-visible value.
    let linked_rating: Option<f64> = row.get(13);
    let rating_pair = linked_die.is_some() || linked_die_after.is_some() || linked_rating.is_some();
    let primary_type: String = row.get(1);
    let primary_die: Option<i32> = row.get(4);
    let primary_die_after: Option<i32> = row.get(5);
    let primary = ActivityItem {
        event_id: id,
        // The issue receipt of a rating pair can be an idempotent no-op
        // `issue_command`; the dice step proves the user rated.
        event_type: if rating_pair {
            "rate".to_string()
        } else {
            primary_type
        },
        timestamp: row.get(2),
        die_before: if rating_pair { linked_die } else { primary_die },
        die_after: if rating_pair {
            linked_die_after.or(primary_die_after)
        } else {
            primary_die_after
        },
        rating: if rating_pair {
            linked_rating.or(row.get(6))
        } else {
            row.get(6)
        },
        issue_id: row.get(7),
        issue_number: row.get(8),
        thread_id: row.get(9),
        thread_title: row.get(10),
    };
    // Type filtering decides on the reader-visible action, not on the raw row.
    // A snooze whose roll is selected emits only its companion; a coalesced
    // rating still emits its (possibly `issue_command`) primary as `rate`.
    let include_primary: bool = row.get(24);
    let include_companion: bool = row.get(25);
    let mut items = Vec::with_capacity(2);
    if include_primary {
        items.push((
            StreamKey {
                micros,
                id,
                sub: SUB_PRIMARY,
            },
            primary,
        ));
    }
    if include_companion {
        if let Some(roll_id) = row.get::<_, Option<i32>>(14) {
            items.push((
                StreamKey {
                    micros,
                    id,
                    sub: SUB_LINKED_ROLL,
                },
                ActivityItem {
                    event_id: roll_id,
                    event_type: row.get(15),
                    timestamp: row.get(16),
                    die_before: row.get(17),
                    die_after: row.get(18),
                    rating: row.get(19),
                    issue_id: row.get(20),
                    issue_number: row.get(21),
                    thread_id: row.get(22),
                    thread_title: row.get(23),
                },
            ));
        }
    }
    items
}

/// True when `key` comes after `cursor` in the newest-first stream order.
///
/// Stream order is `(timestamp, id)` descending; inside one primary the
/// sub-position ascends so the primary precedes the roll it caused. A cursor can
/// name either member of a pair, so this comparison alone decides boundaries.
fn stream_after(key: StreamKey, cursor: StreamKey) -> bool {
    (key.micros, key.id) < (cursor.micros, cursor.id)
        || ((key.micros, key.id) == (cursor.micros, cursor.id) && key.sub > cursor.sub)
}

/// Select one page from logical items already in newest-first stream order.
///
/// Returns the page and the continuation token, which is the stream key of the
/// last returned item whenever more items exist.
fn paginate(
    items: Vec<(StreamKey, ActivityItem)>,
    after: Option<StreamKey>,
    limit: usize,
) -> (Vec<ActivityItem>, Option<String>) {
    let mut remaining = items
        .into_iter()
        .filter(|(key, _)| after.is_none_or(|after| stream_after(*key, after)));
    let page: Vec<(StreamKey, ActivityItem)> = remaining.by_ref().take(limit).collect();
    let has_more = remaining.next().is_some();
    let token = if has_more {
        page.last().map(|(key, _)| encode_cursor(*key))
    } else {
        None
    };
    (page.into_iter().map(|(_, item)| item).collect(), token)
}

/// Unknown IANA zones surface as PostgreSQL `22023` while the page SQL resolves
/// reader-local day bounds. Only that specific SQLSTATE is a client mistake;
/// a transport failure, timeout or cancellation must stay a server-side error
/// so the retry policy never treats an outage as a permanent bad request.
fn activity_query_error(error: tokio_postgres::Error) -> ApiError {
    if error.code() == Some(&tokio_postgres::error::SqlState::INVALID_PARAMETER_VALUE) {
        ApiError::BadRequest("Invalid activity timezone".to_string())
    } else {
        db::query_error(error)
    }
}

/// List the authenticated reader's activity stream.
///
/// Bounded, owner-scoped logical actions in causal order with stable cursor
/// pagination.
#[utoipa::path(
    get,
    path = "/api/v2/activity",
    tag = "activity",
    operation_id = "list_activity",
    params(ActivityQuery),
    responses(
        (status = 200, description = "Owner-scoped activity history", body = ActivityResponse),
        (status = 400, description = "Malformed page token, invalid activity filter or unknown time zone. A query string that does not deserialize is rejected as plain text.", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn list_activity(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<ActivityQuery>,
) -> Result<Json<ActivityResponse>, ApiError> {
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let filters = ActivityFilters::parse(&query)?;
    let token = query.page_token.as_deref().or(query.cursor.as_deref());
    let after = token.map(parse_cursor).transpose()?;
    // Each primary yields at least one item and the cursor's own primary yields
    // at most two already-returned items, so `limit + 2` primaries always prove
    // whether another item follows the page.
    let primary_limit = limit + 2;
    let after_timestamp: Option<DateTime<Utc>> = after
        .map(|key| DateTime::<Utc>::from_timestamp_micros(key.micros).ok_or_else(bad_cursor))
        .transpose()?;
    let after_id: Option<i32> = after.map(|key| key.id);

    let connection = db::checkout(&state).await?;
    // The page SQL evaluates `AT TIME ZONE $10` itself for date-filtered
    // requests, so the same statement both resolves the reader's day bounds and
    // validates the IANA zone. No separate probe round trip: a transient probe
    // failure must never be reported as a deterministic 400.
    let rows = connection
        .query(
            ACTIVITY_PAGE_SQL,
            &[
                &user.id(),
                &after_timestamp,
                &after_id,
                &primary_limit,
                &filters.search,
                &filters.series,
                &filters.event_type,
                &filters.date_from,
                &filters.date_to,
                &filters.timezone,
            ],
        )
        .await
        .map_err(activity_query_error)?;

    let items: Vec<(StreamKey, ActivityItem)> = rows.iter().flat_map(logical_items).collect();
    let (items, next_page_token) = paginate(items, after, limit as usize);
    let next_cursor = next_page_token.clone();

    Ok(Json(ActivityResponse {
        activities: items.clone(),
        events: items.clone(),
        items,
        next_page_token,
        next_cursor,
    }))
}

/// The runtime mount and canonical contract share one registration (#6764).
pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::new().routes(utoipa_axum::routes!(list_activity))
}

#[cfg(test)]
mod contract_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn token(value: serde_json::Value) -> String {
        URL_SAFE_NO_PAD.encode(value.to_string())
    }

    #[test]
    fn cursor_round_trips() {
        let key = StreamKey {
            micros: 1_794_150_114_440_000,
            id: 42,
            sub: SUB_LINKED_ROLL,
        };
        assert_eq!(parse_cursor(&encode_cursor(key)).unwrap(), key);
    }

    fn item(event_id: i32) -> ActivityItem {
        ActivityItem {
            event_id,
            event_type: "roll".into(),
            timestamp: String::new(),
            die_before: None,
            die_after: None,
            rating: None,
            issue_id: None,
            thread_id: None,
            thread_title: None,
            issue_number: None,
        }
    }

    #[test]
    fn paginate_resumes_between_a_snooze_and_its_roll() {
        let snooze = StreamKey {
            micros: 10,
            id: 2,
            sub: SUB_PRIMARY,
        };
        let roll = StreamKey {
            sub: SUB_LINKED_ROLL,
            ..snooze
        };
        let items = vec![(snooze, item(2)), (roll, item(1))];
        let (first, token) = paginate(items.clone(), None, 1);
        assert_eq!(first, vec![item(2)]);
        let after = parse_cursor(&token.expect("more")).unwrap();
        let (second, token) = paginate(items.clone(), Some(after), 1);
        assert_eq!(second, vec![item(1)]);
        assert!(token.is_none());
        // A cursor on the companion must not replay the primary above it.
        let (repeated, token) = paginate(items, Some(roll), 1);
        assert!(repeated.is_empty());
        assert!(token.is_none());
    }

    #[test]
    fn activity_filters_normalize_and_reject_bad_input() {
        let filters = ActivityFilters::parse(&ActivityQuery {
            limit: None,
            page_token: None,
            cursor: None,
            q: Some("  Saga  ".into()),
            series: Some(" astro ".into()),
            event_type: Some(" RATE ".into()),
            date_from: Some(" 2026-11-08 ".into()),
            date_to: Some("2026-11-09".into()),
            timezone: Some(" America/Chicago ".into()),
        })
        .unwrap();
        assert_eq!(
            filters,
            ActivityFilters {
                search: Some("Saga".into()),
                series: Some("astro".into()),
                event_type: Some("rate".into()),
                date_from: Some("2026-11-08".into()),
                date_to: Some("2026-11-09".into()),
                timezone: "America/Chicago".into(),
            }
        );

        let defaults = ActivityFilters::parse(&ActivityQuery {
            limit: None,
            page_token: None,
            cursor: None,
            q: None,
            series: None,
            event_type: None,
            date_from: None,
            date_to: None,
            timezone: None,
        })
        .unwrap();
        assert_eq!(defaults, ActivityFilters::default());

        let bad = [
            ActivityQuery {
                event_type: Some("not_a_type".into()),
                ..defaults_query()
            },
            ActivityQuery {
                q: Some("x".repeat(MAX_FILTER_LENGTH + 1)),
                ..defaults_query()
            },
            ActivityQuery {
                date_from: Some("11/08/2026".into()),
                ..defaults_query()
            },
            ActivityQuery {
                date_from: Some("2026-11-10".into()),
                date_to: Some("2026-11-09".into()),
                ..defaults_query()
            },
            ActivityQuery {
                timezone: Some("Bad;Zone".into()),
                ..defaults_query()
            },
        ];
        for query in bad {
            assert!(
                matches!(ActivityFilters::parse(&query), Err(ApiError::BadRequest(_))),
                "{query:?} must be rejected"
            );
        }
    }

    #[test]
    fn activity_type_allowlist_matches_the_events_history_emits() {
        let parsed = ActivityFilters::parse(&ActivityQuery {
            event_type: Some(" ISSUE_READ ".into()),
            ..defaults_query()
        })
        .unwrap();
        assert_eq!(parsed.event_type.as_deref(), Some("issue_read"));
        // Production writes `issue_read` (mark_issue_read); `read` exists only in
        // an unrelated legacy test fixture and can never appear in History.
        assert!(matches!(
            ActivityFilters::parse(&ActivityQuery {
                event_type: Some("read".into()),
                ..defaults_query()
            }),
            Err(ApiError::BadRequest(_))
        ));
    }

    /// The generated client's `type` union must be exactly the server's
    /// allowlist, so the frontend select and the API can never drift silently.
    #[test]
    fn activity_type_query_enum_matches_the_server_allowlist() {
        let schema = serde_json::to_value(crate::openapi::canonical_openapi()).unwrap();
        let parameter = schema["paths"]["/api/v2/activity"]["get"]["parameters"]
            .as_array()
            .expect("activity parameters")
            .iter()
            .find(|param| param["name"] == "type")
            .expect("type filter parameter")
            .clone();
        let declared = &parameter["schema"];
        let declared_values = if let Some(values) = declared["enum"].as_array() {
            values.clone()
        } else {
            let reference = declared["$ref"]
                .as_str()
                .expect("type filter must be an enum or a schema reference");
            let name = reference.rsplit('/').next().unwrap();
            schema["components"]["schemas"][name]["enum"]
                .as_array()
                .expect("referenced type filter must be an enum")
                .clone()
        };
        let values: Vec<&str> = declared_values
            .iter()
            .map(|value| value.as_str().expect("string enum value"))
            .collect();
        assert_eq!(values, ACTIVITY_TYPES);
    }

    fn defaults_query() -> ActivityQuery {
        ActivityQuery {
            limit: None,
            page_token: None,
            cursor: None,
            q: None,
            series: None,
            event_type: None,
            date_from: None,
            date_to: None,
            timezone: None,
        }
    }

    #[tokio::test]
    async fn invalid_activity_filters_reject_before_database_access() {
        use crate::{config::Config, AppState};

        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let state = Arc::new(AppState::new(config).unwrap());
        let query = ActivityQuery {
            event_type: Some("bogus".into()),
            ..defaults_query()
        };
        assert!(matches!(
            list_activity(State(state), AuthenticatedUser::for_test(1), Query(query)).await,
            Err(ApiError::BadRequest(_))
        ));
    }

    #[tokio::test]
    async fn activity_routes_require_authentication_before_database_access() {
        use crate::{config::Config, router, AppState};
        use axum::{
            body::Body,
            http::{Request, StatusCode},
        };
        use tower::ServiceExt;

        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let app = router(Arc::new(AppState::new(config).unwrap()));
        for path in ["/api/v2/activity"] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
        }
    }

    // ---- Disposable PostgreSQL: the exact production router handler ----

    /// The November 8, 2026 production sequence for user 1 (America/Chicago
    /// 09:42–10:01, stored as UTC), including the timestamp-inverted
    /// snooze/roll pairs and the two-row rating. Legacy Roll offers are written
    /// with only `session_id`, so the ownership trigger attributes them.
    /// User 2 owns interleaved activity that must never appear for user 1.
    const PRODUCTION_SEQUENCE: &str = r#"
        INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2');
        INSERT INTO threads
            (id, user_id, title, issues_remaining, status,
             queue_position, total_issues, reading_progress)
        VALUES (3153, 1, 'Saga', 3, 'active', 1, 12, '25%'),
               (3469, 1, 'Paper Girls', 3, 'active', 2, 12, '25%'),
               (8417, 1, 'Astro City: Astra', 1, 'active', 3, 2, '50%'),
               (9001, 2, 'Other Reader Series', 3, 'active', 1, 4, '0%');
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (1121330, 3153, '4', 'unread', now(), 1),
               (25301, 3469, '7', 'unread', now(), 1),
               (52329, 8417, '2', 'read', now(), 1),
               (90001, 9001, '1', 'unread', now(), 1);
        INSERT INTO sessions (id, user_id, start_die) VALUES (1018133, 1, 6);
        INSERT INTO sessions (id, user_id, start_die) VALUES (2000001, 2, 6);
        INSERT INTO events (id, type, timestamp, session_id, selected_thread_id, die,
                            result, issue_id, issue_number, context)
        VALUES (1050511, 'roll', '2026-11-08 15:42:35.028+00', 1018133, 3153, 6, 2,
                1121330, '4', '{"roll_offer_key":"roll-offer-a1","snoozed_thread_id":null}'),
               (1050513, 'roll', '2026-11-08 15:46:25.467+00', 1018133, 3469, 8, 5,
                25301, '7', '{"roll_offer_key":"roll-offer-b2","snoozed_thread_id":3153}'),
               (1050515, 'roll', '2026-11-08 15:46:34.066+00', 1018133, 8417, 10, 7,
                52329, '2', '{"roll_offer_key":"roll-offer-c3","snoozed_thread_id":3469}');
        INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id, context)
        VALUES (1050512, 'snooze', '2026-11-08 15:46:25.515+00', 1, 6, 8, 3153,
                '{"dice_command_key":"roll-offer-b2-snooze"}'),
               (1050514, 'snooze', '2026-11-08 15:46:34.105+00', 1, 8, 10, 3469,
                '{"dice_command_key":"roll-offer-c3-snooze"}');
        INSERT INTO events (id, type, timestamp, user_id, thread_id, issue_id, issue_number,
                            rating, issues_read, die_after, context)
        VALUES (1050517, 'rate', '2026-11-08 16:01:54.388+00', 1, 8417, 52329, '2', 4.5, 1, 8,
                '{"issue_command_key":"rate-key-1","source":"roll"}');
        INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id, issue_id,
                            rating, context)
        VALUES (1050516, 'rate', '2026-11-08 16:01:54.440+00', 1, 10, 8, 8417, 52329, 4.5,
                '{"dice_command_key":"roll-rating-8417-rate-key-1"}');
        INSERT INTO events (id, type, timestamp, session_id, selected_thread_id, die,
                            result, issue_id, issue_number, context)
        VALUES (1050518, 'roll', '2026-11-08 15:46:30.000+00', 2000001, 9001, 6, 1,
                90001, '1', '{"roll_offer_key":"roll-offer-b2"}');
        INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id, context)
        VALUES (1050519, 'snooze', '2026-11-08 15:46:30.100+00', 2, 6, 8, 9001,
                '{"dice_command_key":"roll-offer-b2-snooze"}');
    "#;

    type Summary<'a> = (i32, &'a str, Option<i32>, Option<i32>, Option<f64>);

    /// (event id, type, die_before, die_after, rating) the owner must see,
    /// newest first.
    const EXPECTED: [Summary<'static>; 6] = [
        (1050517, "rate", Some(10), Some(8), Some(4.5)),
        (1050514, "snooze", Some(8), Some(10), None),
        (1050515, "roll", Some(10), None, None),
        (1050512, "snooze", Some(6), Some(8), None),
        (1050513, "roll", Some(8), None, None),
        (1050511, "roll", Some(6), None, None),
    ];

    pub(super) async fn seeded_state(
        statements: &str,
    ) -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
        let _admin = crate::test_support::required_test_admin_url();
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let guard = crate::test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("test connection");
        connection
            .batch_execute(statements)
            .await
            .expect("seed canonical schema");
        (state, guard)
    }

    fn query_with_filters(
        limit: i64,
        page_token: Option<String>,
        filters: &ActivityFilters,
    ) -> ActivityQuery {
        ActivityQuery {
            limit: Some(limit),
            page_token,
            cursor: None,
            q: filters.search.clone(),
            series: filters.series.clone(),
            event_type: filters.event_type.clone(),
            date_from: filters.date_from.clone(),
            date_to: filters.date_to.clone(),
            timezone: Some(filters.timezone.clone()),
        }
    }

    async fn page(
        state: &Arc<AppState>,
        user_id: i32,
        limit: i64,
        page_token: Option<String>,
    ) -> Result<ActivityResponse, ApiError> {
        page_with_filters(
            state,
            user_id,
            limit,
            page_token,
            ActivityFilters::default(),
        )
        .await
    }

    async fn page_with_filters(
        state: &Arc<AppState>,
        user_id: i32,
        limit: i64,
        page_token: Option<String>,
        filters: ActivityFilters,
    ) -> Result<ActivityResponse, ApiError> {
        list_activity(
            State(state.clone()),
            AuthenticatedUser::for_test(user_id),
            Query(query_with_filters(limit, page_token, &filters)),
        )
        .await
        .map(|Json(response)| response)
    }

    pub(super) async fn all_pages(
        state: &Arc<AppState>,
        user_id: i32,
        limit: i64,
    ) -> Vec<ActivityItem> {
        all_pages_with_filters(state, user_id, limit, ActivityFilters::default()).await
    }

    async fn all_pages_with_filters(
        state: &Arc<AppState>,
        user_id: i32,
        limit: i64,
        filters: ActivityFilters,
    ) -> Vec<ActivityItem> {
        let mut items = Vec::new();
        let mut token = None;
        for _ in 0..50 {
            let response = page_with_filters(state, user_id, limit, token, filters.clone())
                .await
                .expect("page");
            assert!(response.items.len() <= limit as usize);
            assert_eq!(response.next_page_token, response.next_cursor);
            items.extend(response.items);
            token = response.next_page_token;
            if token.is_none() {
                return items;
            }
        }
        panic!("pagination did not terminate");
    }

    fn summary(items: &[ActivityItem]) -> Vec<Summary<'_>> {
        items
            .iter()
            .map(|item| {
                (
                    item.event_id,
                    item.event_type.as_str(),
                    item.die_before,
                    item.die_after,
                    item.rating,
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn production_sequence_is_causal_complete_and_stable_across_page_sizes() {
        let (state, _db) = seeded_state(PRODUCTION_SEQUENCE).await;
        for limit in [1, 2, 3, 4, 50] {
            let items = all_pages(&state, 1, limit).await;
            assert_eq!(summary(&items), EXPECTED.to_vec(), "limit={limit}");
        }
        let items = all_pages(&state, 1, 50).await;
        let rating = items.first().unwrap();
        assert_eq!(rating.issue_id, Some(52329));
        assert_eq!(rating.issue_number.as_deref(), Some("2"));
        assert_eq!(rating.thread_title.as_deref(), Some("Astro City: Astra"));
        assert_eq!(rating.timestamp, "2026-11-08T16:01:54.388000Z");
        assert_eq!(items[3].thread_title.as_deref(), Some("Saga"));
        assert_eq!(items[1].thread_title.as_deref(), Some("Paper Girls"));
    }

    /// The first page is the newest activity, including an action taken today,
    /// and the id breaks a timestamp tie. A cursor issued before a newer insert
    /// still walks the older tail with no duplicate and no gap.
    #[tokio::test]
    async fn newest_first_page_leads_with_today_and_the_cursor_survives_an_insert() {
        let (state, _db) = seeded_state(
            r#"
            INSERT INTO users (id, username) VALUES (1, 'reader');
            INSERT INTO events (id, type, timestamp, user_id, issue_number, context)
            VALUES (1, 'roll', '2026-10-01 12:00:00+00', 1, '1', '{}'),
                   (2, 'roll', '2026-10-01 12:00:00+00', 1, '2', '{}'),
                   (3, 'roll', now(), 1, '3', '{}'),
                   (4, 'roll', now(), 1, '4', '{}');
            "#,
        )
        .await;

        // `now()` rows tie on timestamp, so id DESC decides: 4 before 3.
        let first = page(&state, 1, 2, None).await.expect("first page");
        assert_eq!(ids(&first.items), vec![4, 3]);
        let token = first.next_page_token.expect("older page exists");

        // A new action arrives between pages. It is newer than the cursor, so
        // it belongs to no later page, and the anchored tail stays exact.
        let connection = db::checkout(&state).await.expect("test connection");
        connection
            .execute(
                "INSERT INTO events (id, type, timestamp, user_id, issue_number, context)
                 VALUES (5, 'roll', clock_timestamp(), 1, '5', '{}')",
                &[],
            )
            .await
            .expect("insert a newer action");

        let second = page(&state, 1, 2, Some(token)).await.expect("second page");
        assert_eq!(ids(&second.items), vec![2, 1]);
        assert!(second.next_page_token.is_none());

        // A fresh walk sees the insert at the top and every older row once.
        assert_eq!(ids(&all_pages(&state, 1, 2).await), vec![5, 4, 3, 2, 1]);
    }

    #[tokio::test]
    async fn page_size_is_clamped_to_the_bounded_range() {
        let (state, _db) = seeded_state(
            r#"
            INSERT INTO users (id, username) VALUES (1, 'reader');
            INSERT INTO events (id, type, timestamp, user_id, issue_number, context)
            VALUES (1, 'roll', '2026-10-01 12:00:00+00', 1, '1', '{}'),
                   (2, 'roll', '2026-10-02 12:00:00+00', 1, '2', '{}'),
                   (3, 'roll', '2026-10-03 12:00:00+00', 1, '3', '{}');
            "#,
        )
        .await;
        for limit in [0, -7] {
            let response = page(&state, 1, limit, None).await.expect("clamped low");
            assert_eq!(response.items.len(), 1, "limit={limit}");
            assert!(response.next_page_token.is_some(), "limit={limit}");
        }
        let response = page(&state, 1, 10_000, None).await.expect("clamped high");
        assert_eq!(ids(&response.items), vec![3, 2, 1]);
        assert!(response.next_page_token.is_none());
    }

    #[tokio::test]
    async fn other_readers_never_see_or_link_the_owners_activity() {
        let (state, _db) = seeded_state(PRODUCTION_SEQUENCE).await;
        // User 2 reused the same offer key text: linkage stays owner-scoped,
        // so user 2's roll follows user 2's snooze and nothing of user 1 leaks.
        let items = all_pages(&state, 2, 1).await;
        assert_eq!(
            summary(&items),
            vec![
                (1050519, "snooze", Some(6), Some(8), None),
                (1050518, "roll", Some(6), None, None),
            ]
        );
        assert!(all_pages(&state, 3, 10).await.is_empty());
    }

    #[tokio::test]
    async fn activity_items_do_not_expose_session_id() {
        // #4350 bridge retirement: the response shape carries no session_id
        // even for legacy events stamped with one, and reads create no row.
        let (state, _db) = seeded_state(PRODUCTION_SEQUENCE).await;
        let conn = db::checkout(&state).await.expect("test connection");
        let before = conn
            .query_one("SELECT count(*)::int FROM sessions", &[])
            .await
            .unwrap()
            .get::<_, i32>(0);
        let items = all_pages(&state, 1, 10).await;
        assert!(!items.is_empty());
        for item in &items {
            let value = serde_json::to_value(item).unwrap();
            assert!(value.get("session_id").is_none(), "{value}");
        }
        let after = conn
            .query_one("SELECT count(*)::int FROM sessions", &[])
            .await
            .unwrap()
            .get::<_, i32>(0);
        assert_eq!(before, after);
    }

    #[tokio::test]
    async fn distinct_rating_commands_are_never_merged() {
        let (state, _db) = seeded_state(
            r#"
            INSERT INTO users (id, username) VALUES (1, 'reader-1');
            INSERT INTO threads
                (id, user_id, title, issues_remaining, status,
                 queue_position, total_issues, reading_progress)
            VALUES (10, 1, 'Saga', 3, 'active', 1, 12, '25%');
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (100, 10, '1', 'read', now(), 1);
            -- Command A: issue receipt + dice step (one action).
            INSERT INTO events (id, type, timestamp, user_id, thread_id, issue_id, rating,
                                die_after, context)
            VALUES (1, 'rate', '2026-11-08 16:00:00.000+00', 1, 10, 100, 4.5, 8,
                    '{"issue_command_key":"command-a"}');
            INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id,
                                issue_id, rating, context)
            VALUES (2, 'rate', '2026-11-08 16:00:00.050+00', 1, 10, 8, 10, 100, 4.5,
                    '{"dice_command_key":"roll-rating-10-command-a"}');
            -- Command B: a separate rating of the same issue and value one
            -- second later, without a receipt pair. It must stay separate.
            INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id,
                                issue_id, rating, context)
            VALUES (3, 'rate', '2026-11-08 16:00:01.000+00', 1, 8, 6, 10, 100, 4.5,
                    '{"dice_command_key":"roll-rating-10-command-b"}');
            -- Legacy rating rows with no linkage keys stay separate.
            INSERT INTO events (id, type, timestamp, user_id, thread_id, issue_id, rating)
            VALUES (4, 'rate', '2026-11-08 16:00:01.100+00', 1, 10, 100, 4.5),
                   (5, 'rate', '2026-11-08 16:00:01.200+00', 1, 10, 100, 4.5);
            "#,
        )
        .await;
        for limit in [1, 2, 10] {
            let items = all_pages(&state, 1, limit).await;
            assert_eq!(
                summary(&items),
                vec![
                    (5, "rate", None, None, Some(4.5)),
                    (4, "rate", None, None, Some(4.5)),
                    (3, "rate", Some(8), Some(6), Some(4.5)),
                    (1, "rate", Some(10), Some(8), Some(4.5)),
                ],
                "limit={limit}"
            );
        }
    }

    /// An idempotent no-op rating receipt is stored as `issue_command` with a
    /// NULL rating while the linked dice step carries the real value. The
    /// coalesced logical action must show that rating, not `null`, and must
    /// remain one action at every page size (the Python History timeline shows
    /// the same rated value with its die transition).
    #[tokio::test]
    async fn no_op_rating_receipt_uses_the_linked_dice_steps_rating() {
        let (state, _db) = seeded_state(
            r#"
            INSERT INTO users (id, username) VALUES (1, 'reader-1');
            INSERT INTO threads
                (id, user_id, title, issues_remaining, status,
                 queue_position, total_issues, reading_progress)
            VALUES (10, 1, 'Saga', 3, 'active', 1, 12, '25%');
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (100, 10, '1', 'read', now(), 1);
            -- issue_service records an unchanged rating as issue_command with
            -- rating NULL; the idempotency key still links both durable rows.
            INSERT INTO events (id, type, timestamp, user_id, thread_id, issue_id, issue_number,
                                rating, context)
            VALUES (1, 'issue_command', '2026-11-08 16:02:00.000+00', 1, 10, 100, '1', NULL,
                    '{"issue_command_key":"no-op-key","source":"roll"}');
            -- dice_mutation persists the real rating and the die step.
            INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id, issue_id,
                                rating, context)
            VALUES (2, 'rate', '2026-11-08 16:02:00.050+00', 1, 10, 8, 10, 100, 4.5,
                    '{"dice_command_key":"roll-rating-10-no-op-key"}');
            "#,
        )
        .await;
        for limit in [1, 2, 10] {
            let items = all_pages(&state, 1, limit).await;
            assert_eq!(
                summary(&items),
                vec![(1, "rate", Some(10), Some(8), Some(4.5))],
                "limit={limit}"
            );
        }
        let items = all_pages(&state, 1, 10).await;
        assert_eq!(items[0].issue_id, Some(100));
        assert_eq!(items[0].thread_title.as_deref(), Some("Saga"));
    }

    /// Exercise the real write handlers, not hand-authored event rows. The
    /// chosen offers can vary, but their causal order and die transitions cannot.
    #[tokio::test]
    async fn fresh_roll_direct_rating_and_reset_are_causal_and_owner_scoped() {
        use crate::{
            issue_handler::read_rate_issue,
            issue_service::IssueReadRateRequest,
            roll_offer::{offer, RollOfferRequest},
            roll_reset::{reset, ResetDiceRequest},
        };
        use axum::extract::Path;

        let (state, _db) = seeded_state(
            r#"
            INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2');
            INSERT INTO sessions (id, user_id, start_die) VALUES (1, 1, 6), (2, 2, 6);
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
                idempotency_key: "activity-first-offer".into(),
                expected_pending_thread_id: None,
            }),
        )
        .await
        .expect("first roll");
        assert_eq!(first.die_size, 6);

        let Json(second) = offer(
            State(state.clone()),
            owner,
            Json(RollOfferRequest {
                timezone: None,
                snoozed_thread_ids: vec![],
                idempotency_key: "activity-second-offer".into(),
                expected_pending_thread_id: Some(first.thread_id),
            }),
        )
        .await
        .expect("reroll");
        assert_eq!(second.snoozed_thread_id, Some(first.thread_id));
        assert_ne!(first.thread_id, second.thread_id);
        assert_eq!(second.die_size, 8);

        let rolled_issue_id = second.issue_id.expect("rolled issue");
        let direct_issue_id = first.issue_id.expect("snoozed issue");
        let Json(rolled_rating) = read_rate_issue(
            State(state.clone()),
            owner,
            Path(rolled_issue_id),
            Json(IssueReadRateRequest {
                status: Some("read".into()),
                rating: Some(3.0),
                issue_number_alias: None,
                idempotency_key: "activity-roll-rating".into(),
                source: Some("roll_offer".into()),
            }),
        )
        .await
        .expect("rate offered comic");
        assert!(rolled_rating.read_event_created);
        assert!(rolled_rating.rating_event_created);
        let rated_die = rolled_rating
            .die_after
            .expect("Roll rating changes the die");
        assert_eq!(rated_die, 10);

        let Json(direct_rating) = read_rate_issue(
            State(state.clone()),
            owner,
            Path(direct_issue_id),
            Json(IssueReadRateRequest {
                status: Some("read".into()),
                rating: Some(4.0),
                issue_number_alias: None,
                idempotency_key: "activity-direct-rating".into(),
                source: Some("direct".into()),
            }),
        )
        .await
        .expect("direct read of a snoozed comic");
        assert!(direct_rating.read_event_created);
        assert!(direct_rating.rating_event_created);
        assert_eq!(direct_rating.die_after, None);

        let Json(reset_receipt) = reset(
            State(state.clone()),
            owner,
            Json(ResetDiceRequest {
                idempotency_key: "activity-reset-dice".into(),
            }),
        )
        .await
        .expect("reset dice");
        assert_eq!(reset_receipt.die, 6);
        assert!(!reset_receipt.replayed);

        // The same client key is legal for another reader and must never
        // leak into the owner's activity stream.
        let Json(other_reset) = reset(
            State(state.clone()),
            AuthenticatedUser::for_test(2),
            Json(ResetDiceRequest {
                idempotency_key: "activity-reset-dice".into(),
            }),
        )
        .await
        .expect("other reader reset");
        assert!(!other_reset.replayed);

        for limit in [1, 2, 50] {
            let items = all_pages(&state, 1, limit).await;
            let types: Vec<&str> = items.iter().map(|item| item.event_type.as_str()).collect();
            assert_eq!(
                types,
                ["reset_dice", "rate", "rate", "snooze", "roll", "roll"]
            );
            assert_eq!(items[0].die_before, Some(rated_die));
            assert_eq!(items[0].die_after, Some(6));
            assert_eq!(items[1].issue_id, Some(direct_issue_id));
            assert_eq!(items[1].rating, Some(4.0));
            assert_eq!(items[1].die_before, None);
            assert_eq!(items[1].die_after, None);
            assert_eq!(items[2].issue_id, Some(rolled_issue_id));
            assert_eq!(items[2].rating, Some(3.0));
            assert_eq!(items[2].die_before, Some(8));
            assert_eq!(items[2].die_after, Some(rated_die));
            assert_eq!(items[3].thread_id, Some(first.thread_id));
            assert_eq!(items[3].die_before, Some(6));
            assert_eq!(items[3].die_after, Some(8));
            assert_eq!(items[4].thread_id, Some(second.thread_id));
            assert_eq!(items[4].die_before, Some(8));
            assert_eq!(items[5].thread_id, Some(first.thread_id));
            assert_eq!(items[5].die_before, Some(6));
        }
        let other = all_pages(&state, 2, 1).await;
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].event_type, "reset_dice");
        assert_eq!(other[0].die_after, Some(6));
        assert!(all_pages(&state, 3, 10).await.is_empty());
    }

    #[tokio::test]
    async fn malformed_page_tokens_return_bad_request() {
        let (state, _db) = seeded_state(PRODUCTION_SEQUENCE).await;
        for value in [
            "!!".to_string(),
            token(json!({"t": "garbage", "id": 1, "s": 0})),
            token(json!({"t": 1, "id": 4_294_967_296_i64, "s": 0})),
        ] {
            assert!(matches!(
                page(&state, 1, 10, Some(value)).await,
                Err(ApiError::BadRequest(_))
            ));
        }
    }

    fn ids(items: &[ActivityItem]) -> Vec<i32> {
        items.iter().map(|item| item.event_id).collect()
    }

    #[tokio::test]
    async fn history_filters_combine_and_keep_stable_chronology() {
        let (state, _db) = seeded_state(PRODUCTION_SEQUENCE).await;

        // Literal text matches the primary action's series title. The roll
        // companion of the Paper Girls snooze stays with its primary action.
        let search = ActivityFilters {
            search: Some("PAPER GIRLS".into()),
            ..ActivityFilters::default()
        };
        for limit in [1, 2, 10] {
            assert_eq!(
                ids(&all_pages_with_filters(&state, 1, limit, search.clone()).await),
                vec![1050514, 1050515],
                "search limit={limit}"
            );
        }

        // Series narrows independently of free text.
        let series = ActivityFilters {
            series: Some("astro city".into()),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 3, series).await),
            vec![1050517]
        );

        // A coalesced rating is reader-visible `rate` although one durable row
        // is a dice step; a snooze's linked roll is reader-visible `roll`.
        let rate = ActivityFilters {
            event_type: Some("rate".into()),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 1, rate).await),
            vec![1050517]
        );
        let rolls = ActivityFilters {
            event_type: Some("roll".into()),
            ..ActivityFilters::default()
        };
        for limit in [1, 2, 10] {
            assert_eq!(
                ids(&all_pages_with_filters(&state, 1, limit, rolls.clone()).await),
                vec![1050515, 1050513, 1050511],
                "roll limit={limit}"
            );
        }
        let snoozes = ActivityFilters {
            event_type: Some("snooze".into()),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 2, snoozes).await),
            vec![1050514, 1050512]
        );

        // Combined filters intersect, and clear/reset is the unfiltered stream.
        let combined = ActivityFilters {
            series: Some("Saga".into()),
            event_type: Some("snooze".into()),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 10, combined).await),
            vec![1050512]
        );
        assert_eq!(
            ids(&all_pages(&state, 1, 50).await),
            vec![1050517, 1050514, 1050515, 1050512, 1050513, 1050511]
        );
    }

    /// A no-op rating receipt is stored as `issue_command`, but the logical
    /// action is reader-visible `rate`. Filtering by the durable row type must
    /// not surface it as "Issue command" or spend a bounded page slot on it.
    #[tokio::test]
    async fn type_filter_uses_the_reader_visible_type_of_coalesced_ratings() {
        let (state, _db) = seeded_state(
            r#"
            INSERT INTO users (id, username) VALUES (1, 'reader');
            INSERT INTO threads
                (id, user_id, title, issues_remaining, status,
                 queue_position, total_issues, reading_progress)
            VALUES (10, 1, 'Saga', 3, 'active', 1, 12, '25%');
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (100, 10, '1', 'read', now(), 1);
            INSERT INTO events (id, type, timestamp, user_id, thread_id, issue_id, issue_number,
                                rating, context)
            VALUES (1, 'issue_command', '2026-11-08 16:02:00.000+00', 1, 10, 100, '1', NULL,
                    '{"issue_command_key":"no-op-key","source":"roll"}');
            INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id, issue_id,
                                rating, context)
            VALUES (2, 'rate', '2026-11-08 16:02:00.050+00', 1, 10, 8, 10, 100, 4.5,
                    '{"dice_command_key":"roll-rating-10-no-op-key"}');
            "#,
        )
        .await;

        for limit in [1, 10] {
            let rate = ActivityFilters {
                event_type: Some("rate".into()),
                ..ActivityFilters::default()
            };
            assert_eq!(
                ids(&all_pages_with_filters(&state, 1, limit, rate).await),
                vec![1]
            );
            for raw_type in ["issue_command", "issue_unread"] {
                let filter = ActivityFilters {
                    event_type: Some(raw_type.into()),
                    ..ActivityFilters::default()
                };
                assert!(
                    all_pages_with_filters(&state, 1, limit, filter)
                        .await
                        .is_empty(),
                    "{raw_type} must not return a reader-visible rating"
                );
            }
        }
        assert_eq!(ids(&all_pages(&state, 1, 10).await), vec![1]);
    }

    /// `q` must search what the reader sees. A coalesced rating is stored as a
    /// dice/issue-command pair but rendered and filtered as `rate`; a snooze
    /// carries a `roll` companion. Neither raw receipt text nor the reader label
    /// may be dropped from the search.
    #[tokio::test]
    async fn text_search_matches_reader_visible_type_and_label() {
        let (state, _db) = seeded_state(PRODUCTION_SEQUENCE).await;
        for term in ["rate", "Rated"] {
            let filters = ActivityFilters {
                search: Some(term.into()),
                ..ActivityFilters::default()
            };
            assert_eq!(
                ids(&all_pages_with_filters(&state, 1, 10, filters).await),
                vec![1050517],
                "q={term}"
            );
        }
        // The internal receipt name must not surface a row the UI labels Rated.
        let command = ActivityFilters {
            search: Some("command".into()),
            ..ActivityFilters::default()
        };
        assert!(all_pages_with_filters(&state, 1, 10, command)
            .await
            .is_empty());
        for term in ["roll", "Rolled"] {
            let filters = ActivityFilters {
                search: Some(term.into()),
                ..ActivityFilters::default()
            };
            assert_eq!(
                ids(&all_pages_with_filters(&state, 1, 10, filters).await),
                vec![1050514, 1050515, 1050512, 1050513, 1050511],
                "q={term}"
            );
        }
        let snoozed = ActivityFilters {
            search: Some("Snoozed".into()),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 10, snoozed).await),
            vec![1050514, 1050515, 1050512, 1050513]
        );
    }

    /// `issue_read` is the durable type a read receipt emits, so both the type
    /// filter and the reader label used by `q` must select it. `read` is a legacy
    /// fixture type, never a selectable History filter.
    #[tokio::test]
    async fn issue_read_events_are_filterable_by_type_and_reader_label() {
        let (state, _db) = seeded_state(
            r#"
            INSERT INTO users (id, username) VALUES (1, 'reader');
            INSERT INTO events (id, type, timestamp, user_id, issue_number, context)
            VALUES (1, 'issue_read', '2026-11-08 16:00:00+00', 1, '1', '{}'),
                   (2, 'read', '2026-11-08 16:01:00+00', 1, '2', '{}');
            "#,
        )
        .await;

        let by_type = ActivityFilters {
            event_type: Some("issue_read".into()),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 10, by_type).await),
            vec![1]
        );

        for term in ["issue_read", "Marked read"] {
            let filters = ActivityFilters {
                search: Some(term.into()),
                ..ActivityFilters::default()
            };
            assert_eq!(
                ids(&all_pages_with_filters(&state, 1, 10, filters).await),
                vec![1],
                "q={term}"
            );
        }
    }

    #[tokio::test]
    async fn text_search_finds_a_coalesced_rating_by_reader_type() {
        let (state, _db) = seeded_state(
            r#"
            INSERT INTO users (id, username) VALUES (1, 'reader');
            INSERT INTO threads
                (id, user_id, title, issues_remaining, status,
                 queue_position, total_issues, reading_progress)
            VALUES (10, 1, 'Saga', 3, 'active', 1, 12, '25%');
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (100, 10, '1', 'read', now(), 1);
            INSERT INTO events (id, type, timestamp, user_id, thread_id, issue_id, issue_number,
                                rating, context)
            VALUES (1, 'issue_command', '2026-11-08 16:02:00.000+00', 1, 10, 100, '1', NULL,
                    '{"issue_command_key":"no-op-key","source":"roll"}');
            INSERT INTO events (id, type, timestamp, user_id, die, die_after, thread_id, issue_id,
                                rating, context)
            VALUES (2, 'rate', '2026-11-08 16:02:00.050+00', 1, 10, 8, 10, 100, 4.5,
                    '{"dice_command_key":"roll-rating-10-no-op-key"}');
            "#,
        )
        .await;
        for term in ["rate", "Rated"] {
            let filters = ActivityFilters {
                search: Some(term.into()),
                ..ActivityFilters::default()
            };
            assert_eq!(
                ids(&all_pages_with_filters(&state, 1, 10, filters).await),
                vec![1],
                "q={term}"
            );
        }
        let raw_receipt = ActivityFilters {
            search: Some("issue_command".into()),
            ..ActivityFilters::default()
        };
        assert!(all_pages_with_filters(&state, 1, 10, raw_receipt)
            .await
            .is_empty());
    }

    #[tokio::test]
    async fn only_invalid_parameter_database_errors_are_bad_requests() {
        let (state, _db) =
            seeded_state("INSERT INTO users (id, username) VALUES (1, 'reader');").await;
        let connection = db::checkout(&state).await.expect("test connection");
        // A non-zone SQL error (division by zero) is a server-side failure,
        // not a deterministic client mistake.
        let arithmetic = connection
            .query_one("SELECT 1 / 0", &[])
            .await
            .expect_err("division by zero");
        assert!(!matches!(
            activity_query_error(arithmetic),
            ApiError::BadRequest(_)
        ));
        // An unknown zone is the one case the reader can fix.
        let bad_zone = connection
            .query_one("SELECT now() AT TIME ZONE $1", &[&"Not/AZone"])
            .await
            .expect_err("unknown IANA zone");
        assert!(matches!(
            activity_query_error(bad_zone),
            ApiError::BadRequest(_)
        ));
    }

    #[tokio::test]
    async fn reader_local_date_filters_handle_dst_and_one_sided_ranges() {
        let (state, _db) = seeded_state(
            r#"
            INSERT INTO users (id, username) VALUES (1, 'reader');
            INSERT INTO events (id, type, timestamp, user_id, issue_number, context)
            VALUES (1, 'roll', '2026-11-01 05:30:00+00', 1, '1', '{}'),
                   (2, 'roll', '2026-11-02 05:59:00+00', 1, '2', '{}'),
                   (3, 'roll', '2026-11-02 06:01:00+00', 1, '3', '{}'),
                   (4, 'roll', '2026-11-01 04:59:00+00', 1, '4', '{}');
            "#,
        )
        .await;

        // 2026-11-01 is a 25-hour America/Chicago day: 05:00Z through 06:00Z
        // the next day. Both boundary events stay on the reader's day.
        let dst_day = ActivityFilters {
            date_from: Some("2026-11-01".into()),
            date_to: Some("2026-11-01".into()),
            timezone: "America/Chicago".into(),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 10, dst_day).await),
            vec![2, 1]
        );

        // Each one-sided branch is independent of the other.
        let from_only = ActivityFilters {
            date_from: Some("2026-11-02".into()),
            timezone: "America/Chicago".into(),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 10, from_only).await),
            vec![3]
        );
        let to_only = ActivityFilters {
            date_to: Some("2026-11-01".into()),
            timezone: "America/Chicago".into(),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 10, to_only).await),
            vec![2, 1, 4]
        );
    }

    #[tokio::test]
    async fn reader_local_date_filters_resolve_midnight_and_validate_timezone() {
        let (state, _db) = seeded_state(
            r#"
            INSERT INTO users (id, username) VALUES (1, 'reader');
            INSERT INTO events (id, type, timestamp, user_id, issue_number, context)
            VALUES (1, 'roll', '2026-11-08 05:30:00+00', 1, '1', '{}'),
                   (2, 'rate', '2026-11-08 06:30:00+00', 1, '2', '{}');
            "#,
        )
        .await;

        // 05:30 UTC is 2026-11-07 23:30 in Chicago; 06:30 UTC is already the
        // reader's 2026-11-08. A UTC-bound filter would include both.
        let chicago_day = ActivityFilters {
            date_from: Some("2026-11-08".into()),
            date_to: Some("2026-11-08".into()),
            timezone: "America/Chicago".into(),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 10, chicago_day).await),
            vec![2]
        );
        let utc_day = ActivityFilters {
            date_from: Some("2026-11-08".into()),
            date_to: Some("2026-11-08".into()),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 10, utc_day).await),
            vec![2, 1]
        );
        let chicago_range = ActivityFilters {
            date_from: Some("2026-11-07".into()),
            date_to: Some("2026-11-08".into()),
            timezone: "America/Chicago".into(),
            ..ActivityFilters::default()
        };
        assert_eq!(
            ids(&all_pages_with_filters(&state, 1, 10, chicago_range).await),
            vec![2, 1]
        );

        let bad_zone = ActivityFilters {
            date_from: Some("2026-11-08".into()),
            timezone: "Not/AZone".into(),
            ..ActivityFilters::default()
        };
        assert!(matches!(
            page_with_filters(&state, 1, 10, None, bad_zone).await,
            Err(ApiError::BadRequest(_))
        ));
    }

    #[tokio::test]
    async fn filtered_activity_stays_owner_scoped() {
        let (state, _db) = seeded_state(PRODUCTION_SEQUENCE).await;
        let other_series = ActivityFilters {
            search: Some("Other Reader Series".into()),
            ..ActivityFilters::default()
        };
        assert!(all_pages_with_filters(&state, 1, 10, other_series.clone())
            .await
            .is_empty());
        assert_eq!(
            ids(&all_pages_with_filters(&state, 2, 1, other_series).await),
            vec![1050519, 1050518]
        );
    }
}
