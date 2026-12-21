//! Scoped native Roll v2 resources: the die state and the ordered eligible ids.
//!
//! `GET /api/v2/roll/die-state` and `GET /api/v2/roll/eligible-issue-ids`
//! replace the retired whole-library Roll bootstrap projection with two bounded reads:
//!
//! * the reader's current logical die, the approved d2-d20 ladder and the last
//!   recorded roll, and
//! * the ordered eligible issue identifiers for that die.
//!
//! Both reads issue exactly one PostgreSQL statement, including the token's
//! revocation and credential-epoch check, and both reuse the Reading List
//! evaluator and the [`crate::roll_pool`] top-die bound that
//! `POST /api/v2/roll/offer` uses. The reported identifiers are therefore
//! exactly the set the next offer can select: a reader never sees a face the
//! roll cannot produce, and the roll never picks a face the reader could not
//! see.
//!
//! Temporary snoozes stay browser-owned. The server never reconstructs them
//! from stored state: the browser passes its snoozed thread identifiers in the
//! `snoozed` query parameter and the resource applies exactly those, so the
//! reported pool and the offer's pool stay identical for the same browser
//! state.
//!
//! Both reads describe *committed* state only (#6029). The eligible list is the
//! pool of the committed logical die: an unacted-on offer stays in it, and the
//! read never previews the die step or exclusion that a later Roll Again would
//! record. A preview projected as if it were committed made the board, the
//! in-play count and the selected die disagree after every reroll, manual die
//! change and undo.
use crate::{
    auth::{validate_folded_auth, FoldedAuthRow, VerifiedAccessClaims, FOLDED_AUTH_CTES},
    db,
    dice_state::{self, LATEST_DIE_CTE},
    option_inputs,
    roll_pool::{offer_frontiers, MAX_TEMPORARY_SNOOZES},
    ApiError, AppState,
};
use axum::{
    extract::{Query, State},
    http::HeaderMap,
    response::Response,
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, OnceLock,
    },
};

/// Handler-level query count for the die-state read.
///
/// This counts the query the handler itself issues, so the focused parity
/// runner can prove the request is one round trip including authentication. It
/// is not a server-side statement total: connection-pool recycling and session
/// bookkeeping are outside this counter.
pub static DIE_STATEMENTS_ISSUED: AtomicU64 = AtomicU64::new(0);

/// Handler-level query count for the eligible-identifier read.
///
/// Same caveat as [`DIE_STATEMENTS_ISSUED`]: it counts this handler's query, not
/// every statement the server may execute for the connection.
pub static ELIGIBLE_STATEMENTS_ISSUED: AtomicU64 = AtomicU64::new(0);

/// The most recent Roll recorded for this reader.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RollLastRoll {
    /// The rolled thread.
    pub thread_id: Option<i32>,
    /// The rolled issue.
    pub issue_id: Option<i32>,
    /// The rolled issue number.
    pub issue_number: Option<String>,
    /// The recorded roll result.
    pub result: Option<i32>,
    /// The die that produced the roll.
    pub die: Option<i32>,
    /// When the roll was recorded.
    pub rolled_at: Option<String>,
}

/// The reader's current logical die and the approved ladder.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RollDieStateResponse {
    /// The current logical die.
    pub die: i32,
    /// The approved dice ladder, smallest to largest.
    pub ladder: Vec<i32>,
    /// The die an explicit reset returns to.
    pub default_die: i32,
    /// The most recent recorded roll, when the reader has rolled.
    pub last_roll: Option<RollLastRoll>,
}

/// The ordered eligible issue identifiers for the current die.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RollEligibleIssueIdsResponse {
    /// The logical die that bounded the list.
    pub die: i32,
    /// The eligible issue identifiers, in queue order.
    pub issue_ids: Vec<i32>,
    /// The owning thread identifiers, parallel to `issue_ids`.
    pub thread_ids: Vec<i32>,
    /// Why an empty in-play pool has no faces, when it does.
    /// Derived from the already-loaded Reading List inputs and the eligible
    /// frontiers before the die bound and browser snoozes. `ready` means at least one
    /// frontier is eligible; the other variants name why an empty pool has
    /// no in-play faces (`no_series`, `all_blocked`, `all_completed`,
    /// `all_out_of_pool`). It never carries a list or whole-library report.
    pub pool_reason: crate::reading_constraints::PoolReason,
    /// Authoritative health of the same Reading List snapshot this pool was
    /// projected from (`ok`, `cycle`, or `invalid`), with the exact semantics
    /// of `GET /api/v2/reading-graph`. A cycle stays visible here even when
    /// unaffected series still supply eligible faces, so the reader can reach
    /// the repair card without Roll hiding the problem behind a full d20.
    pub graph_status: crate::reading_graph::ReadingGraphStatus,
    /// Ordered, typed faces of the same bounded pool the next offer draws from.
    /// Comic faces keep the pool order, so `issue_ids`/`thread_ids` stay the
    /// existing consumer contract while the plan names every physical face.
    pub face_plan: crate::roll_faces::plan::RollFacePlan,
    /// The reader's Roll pool version (#7501). It changes whenever any data the
    /// pool reads changes, so mutation responses and pre-drawn rolls can tell
    /// whether this list is still current without reading it again. The
    /// schema marks it optional so clients stay correct against a server
    /// that does not send it yet.
    #[schema(required = false)]
    pub pool_version: i64,
}

/// Query parameters for `GET /api/v2/roll/eligible-issue-ids`.
#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EligibleIssueIdsQuery {
    /// Browser-owned temporary snoozed thread identifiers, comma separated.
    pub snoozed: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LastRollRow {
    thread_id: Option<i32>,
    issue_id: Option<i32>,
    issue_number: Option<String>,
    result: Option<i32>,
    die: Option<i32>,
    rolled_at: Option<String>,
}

impl From<LastRollRow> for RollLastRoll {
    fn from(row: LastRollRow) -> Self {
        Self {
            thread_id: row.thread_id,
            issue_id: row.issue_id,
            issue_number: row.issue_number,
            result: row.result,
            die: row.die,
            rolled_at: row.rolled_at,
        }
    }
}

#[derive(Debug, Deserialize)]
struct DiePayload {
    auth: Option<FoldedAuthRow>,
    die_after: Option<i32>,
    last_roll: Option<LastRollRow>,
}

#[derive(Debug, Deserialize)]
struct EligiblePayload {
    auth: Option<FoldedAuthRow>,
    /// Owner resolved by the folded auth; scopes the Deep Cut history read.
    user_id: Option<i32>,
    snapshot: option_inputs::SnapshotRows,
    die_after: Option<i32>,
    /// The pool version and release date read with the same snapshot.
    pool_version: Option<i64>,
    as_of: Option<String>,
}

fn invalid_projection() -> ApiError {
    ApiError::Internal("Invalid native Roll projection".to_string())
}

fn invalid_snoozes() -> ApiError {
    ApiError::Unprocessable("Invalid temporary snooze identifiers".to_string())
}

/// The last recorded roll, with the same owner source and ordering as the die.
const LAST_ROLL_CTE: &str = r#"last_roll AS (
    SELECT selected_thread_id, issue_id, issue_number, result, die,
           to_char(timestamp AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS rolled_at
    FROM events
    WHERE user_id = (SELECT user_id FROM me) AND type = 'roll'
    ORDER BY timestamp DESC, id DESC
    LIMIT 1
)"#;

/// The die-state projection of the one owner-scoped statement.
const DIE_SELECT: &str = r#"SELECT jsonb_build_object(
    'auth', (SELECT jsonb_build_object(
        'password_epoch', password_epoch,
        'revoked', revoked
    ) FROM auth),
    'die_after', (SELECT die_after FROM die_state),
    'last_roll', (SELECT jsonb_build_object(
        'thread_id', selected_thread_id,
        'issue_id', issue_id,
        'issue_number', issue_number,
        'result', result,
        'die', die,
        'rolled_at', rolled_at
    ) FROM last_roll)
)::text"#;

/// The eligible-identifier projection of the one owner-scoped statement.
const ELIGIBLE_SELECT: &str = r#"SELECT jsonb_build_object(
    'auth', (SELECT jsonb_build_object(
        'password_epoch', password_epoch,
        'revoked', revoked
    ) FROM auth),
    'user_id', (SELECT user_id FROM me),
    'snapshot', (SELECT value FROM snapshot),
    'die_after', (SELECT die_after FROM die_state),
    'pool_version', {POOL_VERSION_SQL},
    'as_of', {AS_OF_SQL}
)::text"#;

/// One statement: the folded authentication, the current die and the last roll.
///
/// The die CTE is the same owner-scoped predicate `dice_state::current_die`
/// uses inside the offer's write transaction, so the read and the roll can
/// never disagree about which outcome is current.
fn die_statement() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!("WITH {FOLDED_AUTH_CTES},\n{LATEST_DIE_CTE},\n{LAST_ROLL_CTE}\n{DIE_SELECT}")
    })
}

/// One statement: the folded authentication, the Reading List snapshot and the die.
///
/// The snapshot CTEs and their projection are the same owner-scoped
/// constraints the pre-authenticated loader uses; only the owner source
/// differs, so the eligible identifiers can never diverge from the offer's
/// eligibility for the same reader.
fn eligible_statement() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            "WITH {FOLDED_AUTH_CTES},\n{SNAPSHOT_CTES},\n{SNAPSHOT_PROJECTION},\n{LATEST_DIE_CTE}\n{ELIGIBLE}",
            SNAPSHOT_CTES = crate::reading_snapshot_sql::snapshot_ctes(),
            SNAPSHOT_PROJECTION = crate::reading_snapshot_sql::snapshot_projection(),
            ELIGIBLE = ELIGIBLE_SELECT
                .replace("{POOL_VERSION_SQL}", pool_version::POOL_VERSION_SQL)
                .replace("{AS_OF_SQL}", pool_version::AS_OF_SQL),
        )
    })
}

/// Read the folded authentication, die and last roll in one statement.
async fn load_die_payload(
    state: &AppState,
    claims: &VerifiedAccessClaims,
) -> Result<DiePayload, ApiError> {
    let expected_epoch = claims.expected_epoch()?;
    let username = claims.username().to_string();
    let jti = claims.jti().to_string();
    let bindings: [&(dyn tokio_postgres::types::ToSql + Sync); 3] =
        [&username, &jti, &expected_epoch];
    let connection = db::checkout(state).await?;
    DIE_STATEMENTS_ISSUED.fetch_add(1, Ordering::Relaxed);
    let row = db::query_one_optional(state, connection, die_statement(), &bindings)
        .await?
        .ok_or_else(invalid_projection)?;
    let encoded: String = row.try_get(0).map_err(db::query_error)?;
    let payload: DiePayload = serde_json::from_str(&encoded).map_err(|error| {
        tracing::error!(%error, "Invalid native Roll die projection");
        invalid_projection()
    })?;
    validate_folded_auth(claims, payload.auth.as_ref())?;
    Ok(payload)
}

/// Read the folded authentication, Reading List snapshot and die in one statement.
async fn load_eligible_payload(
    state: &AppState,
    claims: &VerifiedAccessClaims,
) -> Result<EligiblePayload, ApiError> {
    let expected_epoch = claims.expected_epoch()?;
    let username = claims.username().to_string();
    let jti = claims.jti().to_string();
    let bindings: [&(dyn tokio_postgres::types::ToSql + Sync); 3] =
        [&username, &jti, &expected_epoch];
    let connection = db::checkout(state).await?;
    ELIGIBLE_STATEMENTS_ISSUED.fetch_add(1, Ordering::Relaxed);
    let row = db::query_one_optional(state, connection, eligible_statement(), &bindings)
        .await?
        .ok_or_else(invalid_projection)?;
    let encoded: String = row.try_get(0).map_err(db::query_error)?;
    let payload: EligiblePayload = serde_json::from_str(&encoded).map_err(|error| {
        tracing::error!(%error, "Invalid native Roll eligible-ids projection");
        invalid_projection()
    })?;
    validate_folded_auth(claims, payload.auth.as_ref())?;
    Ok(payload)
}

/// Parse the browser's temporary snooze hints.
///
/// The hints are exclusion hints only: they can remove a thread from the
/// reported pool and can never add one, grant an issue, or change an
/// owner-scoped reading constraint.
fn parse_snoozed(raw: Option<&str>) -> Result<HashSet<i32>, ApiError> {
    let Some(raw) = raw else {
        return Ok(HashSet::new());
    };
    let mut snoozed = HashSet::new();
    let mut count = 0usize;
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let thread_id: i32 = part.parse().map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            invalid_snoozes()
        })?;
        if thread_id <= 0 {
            return Err(invalid_snoozes());
        }
        count += 1;
        if count > MAX_TEMPORARY_SNOOZES {
            return Err(ApiError::Unprocessable(
                "Too many temporary snoozes".to_string(),
            ));
        }
        snoozed.insert(thread_id);
    }
    Ok(snoozed)
}

/// Select the committed die's eligible identifiers.
///
/// Browser snoozes are excluded before the committed die limit, exactly as
/// [`crate::roll_pool::offer_frontiers`] does for `POST /api/v2/roll/offer`.
/// An unacted-on offer remains in the pool when eligible and in range: the
/// die step and exclusion a later Roll Again records are not previewed here.
fn select_pool(
    inputs: option_inputs::OptionInputs,
    die_after: Option<i32>,
    snoozed: &HashSet<i32>,
) -> Result<EligibleSelection, ApiError> {
    let validated = option_inputs::validated_contained(inputs)?;
    let candidates = validated.eligible_frontiers().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Invalid reading constraints".to_string())
    })?;
    let die = dice_state::projected_die(die_after);
    let pool = offer_frontiers(&candidates, snoozed, die);
    // A single reason, derived from the same validated inputs, keeps the
    // empty pool state truthful without re-materializing whole-library
    // diagnostics and without adding database work. It intentionally uses
    // `candidates` before the die bound and browser snoozes, so a pool that
    // is empty only because every face was snoozed still reports `ready`
    // and the frontend's snoozed copy owns the explanation.
    let pool_reason = crate::reading_constraints::pool_reason(validated.inputs(), &candidates);
    // The graph health rides the validator already run for the pool: a cycle
    // is reported even when unaffected series keep the die full, and the
    // frontend uses it to decide whether the audit-heavy diagnostic read is
    // needed. No second snapshot, evaluator run, or SQL round trip.
    let graph_status =
        crate::reading_graph::ReadingGraphStatus::of(validated.inputs(), Some(&validated));
    Ok(EligibleSelection {
        die,
        pool,
        pool_reason,
        graph_status,
    })
}

/// The bounded pool, before ranked action targets are resolved for it.
struct EligibleSelection {
    die: i32,
    pool: Vec<crate::reading_constraints::EligibleFrontier>,
    pool_reason: crate::reading_constraints::PoolReason,
    graph_status: crate::reading_graph::ReadingGraphStatus,
}

/// Compose the response's face plan from the pool and its ranked targets.
fn eligible_response(
    selection: EligibleSelection,
    deep_cut: Option<crate::roll_faces::ActionTarget>,
    finish_him: Option<crate::roll_faces::ActionTarget>,
    pool_version: i64,
) -> RollEligibleIssueIdsResponse {
    let EligibleSelection {
        die,
        pool,
        pool_reason,
        graph_status,
    } = selection;
    let plan = crate::roll_faces::plan::plan_pool(&pool, die, deep_cut, finish_him);
    RollEligibleIssueIdsResponse {
        die,
        issue_ids: pool.iter().map(|item| item.issue_id).collect(),
        thread_ids: pool.iter().map(|item| item.thread_id).collect(),
        pool_reason,
        graph_status,
        face_plan: crate::roll_faces::plan::describe(&plan, die),
        pool_version,
    }
}

/// Select the pool without ranked actions (pure graph-health coverage).
#[cfg(test)]
fn select_eligible(
    inputs: option_inputs::OptionInputs,
    die_after: Option<i32>,
    snoozed: &HashSet<i32>,
) -> Result<RollEligibleIssueIdsResponse, ApiError> {
    Ok(eligible_response(
        select_pool(inputs, die_after, snoozed)?,
        None,
        None,
        0,
    ))
}

/// Read the reader's current logical die, the ladder and the last roll.
#[utoipa::path(
    get,
    path = "/api/v2/roll/die-state",
    tag = "roll",
    operation_id = "die_state",
    description = "The published response is the actual handler DTO, so the current logical die, approved d2-d20 ladder, default die and last roll stay in the live contract.",
    responses(
        (status = 200, description = "Current logical die, approved ladder and last roll", body = RollDieStateResponse),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 500, description = "Invalid native Roll projection", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn die_state(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
) -> Result<Json<RollDieStateResponse>, ApiError> {
    let payload = load_die_payload(&state, &claims).await?;
    Ok(Json(RollDieStateResponse {
        die: dice_state::projected_die(payload.die_after),
        ladder: dice_state::DICE_LADDER.to_vec(),
        default_die: dice_state::DEFAULT_DIE,
        last_roll: payload.last_roll.map(RollLastRoll::from),
    }))
}

/// Read the ordered eligible issue identifiers for the current die.
#[utoipa::path(
    get,
    path = "/api/v2/roll/eligible-issue-ids",
    tag = "roll",
    operation_id = "eligible_issue_ids",
    description = "The ordered eligible issue identifiers for the current die. Temporary snoozes are passed as a query parameter and applied exactly as the offer does. A matching If-None-Match answers 304 from the reader's pool version without running the eligibility query.",
    params(EligibleIssueIdsQuery),
    responses(
        (status = 200, description = "Ordered eligible issue identifiers for the current die", body = RollEligibleIssueIdsResponse),
        (status = 304, description = "The browser's validator still matches the reader's pool version"),
        (status = 400, description = "Query string cannot be parsed (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 422, description = "Invalid temporary snooze identifiers", body = crate::ErrorBody<'static>),
        (status = 500, description = "Invalid native Roll projection", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn eligible_issue_ids(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    request_headers: HeaderMap,
    Query(query): Query<EligibleIssueIdsQuery>,
) -> Result<Response, ApiError> {
    let snoozed = parse_snoozed(query.snoozed.as_deref())?;
    eprintln!("HANDLER entry eligible={}", ELIGIBLE_STATEMENTS_ISSUED.load(std::sync::atomic::Ordering::Relaxed));
    let unchanged = pool_version::not_modified(&state, &claims, &request_headers, &snoozed).await?;
    eprintln!("HANDLER after not_modified unchanged_is_some={} eligible={}", unchanged.is_some(), ELIGIBLE_STATEMENTS_ISSUED.load(std::sync::atomic::Ordering::Relaxed));
    if let Some(unchanged) = unchanged {
        eprintln!("HANDLER returning 304-ish status={}", unchanged.status());
        return Ok(unchanged);
    }
    let payload = load_eligible_payload(&state, &claims).await?;
    let user_id = payload.user_id.ok_or_else(invalid_projection)?;
    let (Some(version), Some(as_of)) = (payload.pool_version, payload.as_of.as_deref()) else {
        return Err(invalid_projection());
    };
    let etag = pool_version::etag(version, as_of, &snoozed);
    let inputs = option_inputs::assemble_snapshot(payload.snapshot)?;
    let selection = select_pool(inputs, payload.die_after, &snoozed)?;
    // Deep Cut (#6790) and Finish Him! (#6795) rank the same bounded pool the
    // offer will rank: each is one owner-scoped statement over at most `die`
    // threads, issued only when the die has a vacancy it could fill.
    //
    // A reader with special faces off (#7528, the default) gets no ranked
    // targets, so the face plan sends comic faces only, as the offer draws.
    let (pool, die) = (&selection.pool, selection.die);
    if !special_faces::enabled(&state, user_id).await? {
        return pool_version::ok_response(eligible_response(selection, None, None, version), &etag);
    }
    let deep_cut = crate::roll_faces::deep_cut::resolve(&state, user_id, pool, die).await?;
    let finish_him =
        crate::roll_faces::finish_him::resolve(&state, user_id, pool, die, deep_cut.is_some())
            .await?;
    pool_version::ok_response(
        eligible_response(selection, deep_cut, finish_him, version),
        &etag,
    )
}

/// The documented operations in this module, registered from their handlers
/// for both the application router and the canonical OpenAPI document (#6758).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(die_state))
        .routes(utoipa_axum::routes!(eligible_issue_ids))
}

pub mod pool_version;
mod special_faces;

#[cfg(test)]
mod graph_health_tests;
#[cfg(test)]
mod tests;
