# DB resilience contract inventory (issue #6039)

This document records the canonical database resilience contract for live
database-backed API routes. It is evidence for issue #6039, not a substitute
for code or tests.

## Canonical contract

- **Checkout/acquire/probe**: `native/roll-service/src/db.rs::checkout`
  acquires a pooled connection, probes with `SELECT 1`, and retries transient
  acquire/probe failures before handler execution.
- **Shared deadline**: `bound_request` installs a per-request task-local
  deadline (`db::scope_request_deadline`); `db::checkout`,
  `db::query_one_optional`, and every production timeout site use remaining
  budget instead of resetting the full request timeout. The migrated sites are
  `reading_session::bootstrap_at`, `reading_session::initialize_at`,
  `dismiss_pending`, `reading_inputs::load_core_inputs`,
  `reading_boundary::get_reading_boundary_explanations`,
  `option_inputs::{load_option_diagnostics,load_frontier_diagnostics}` and
  `recommendation_explanation::get_recommendation_explanation`. `config.rs` and
  the fallback in `db.rs` are the only remaining sources of the configured
  timeout value; no production handler resets it per phase.
- **Classification**: transport/availability SQLSTATEs (`08*`, `53*`,
  `57P01/02/03`) and pre-execution transport failures map to
  `503 database_unavailable`; permanent SQL/data/constraint defects remain
  internal errors, and that includes a permanent pool-acquisition rejection
  (`28*`, `3D*`, `3F*`, `42*`, `22*`, `23*`), which is never retried. Deadlock
  victims remain `DeadlockDetected` (40P01).

### Failure classification and recovery matrix

| Failure class | Detection | Recovery | Public result |
|---|---|---|---|
| Pool wait/create/recycle timeout | `PoolError::Timeout` | Bounded retries inside the shared request deadline, small jittered backoff | `503 database_unavailable` when exhausted |
| Transient backend/connect failure | `PoolError::Backend` without a permanent SQLSTATE | Retry before handler execution, dispose failed socket | `503 database_unavailable` when exhausted |
| Closed pool (`PoolError::Closed`) | Explicit non-transient classification | None; permanent configuration/lifecycle defect | `503 database_unavailable`, no retry |
| Stale/half-open socket, probe timeout/cancel | `SELECT 1` probe fails or times out | Discard physical connection, retry checkout before handler SQL | Recovered 200, or bounded `503` |
| Server restart/failover/wake-up (driver equivalent) | Transport error / 57Pxx on connect or probe | Same pre-execution bounded recovery; no blind write replay | `503` when unrecovered |
| Statement timeout/cancellation | `query_one_optional`/timeout wrappers | Connection discarded, never returned to pool | `503` for availability, `500` for server-rejected statements |
| Lock contention / advisory lock wait | Shared deadline expires while blocked | No mutation was written; no replay after confirmed rollback | Bounded `503`; retry is client-owned |
| Deadlock (`40P01`) | `is_deadlock` in session writers | Bounded same-transaction retry; original error after last attempt | `500` with existing detail, not a 503 |
| Constraint/schema/syntax/auth/config defect (`22*`, `23*`, `28*`, `3D*`, `3F*`, `42*`) | SQLSTATE classification | Never retried, never labeled availability | Existing 500/422/401 contract |
| Ambiguous commit or response loss | Keyed idempotency receipt in `events.context` | Replay the stored receipt only; never re-run the transaction | Original 200 receipt with `replayed: true` |
- **No bypasses**: production code must not call `pool.get()` directly outside
  `db.rs`; enforced by `scripts/check_db_pool_bypass.mjs`.
- **Safe retry boundary**: retries occur only before handler mutation
  (acquire/probe) or where explicitly safe. No blind write replay on ambiguous
  commit.

## Route-family coverage (live mounted v2 surface)

Source: `docs/api/v2-route-inventory.json` (generated). All v2 operations listed
there are native-rust and route through handlers that use `db::checkout` or
canonical db helpers for database access. Representative families:

| Family | Representative operations | Access pattern | Resilience path |
|---|---|---:|---|
| Auth | `/api/v2/auth/login`, `/refresh`, `/me`, `/logout` | read/write, transactions | `db::checkout` + shared deadline |
| Roll | `/api/v2/roll/bootstrap`, `/dice-command`, `/offer`, `/reset` | read/write tx | `db::checkout`, `Pending` tx, query_error/tx_error |
| Issues/Ratings | `PATCH /api/v2/issues/{issue_id}`, cards, read markers | mutation/read tx | `db::checkout` pre-mutation recovery; tx errors classified |
| Reading sessions/undo | reading sessions, snapshots, undo restore | read/write tx | `db::checkout`, tx_error deadlock mapping |
| Queue/Threads | queue entries/orders, thread CRUD/list | read/write | `db::checkout` |
| Reading lists/plans | reading lists, plans, sync, orders | read/write | `db::checkout` |
| Creators/Tags/Prefs | creators, tags, preferences | mostly read, some write | `db::checkout` |
| Metadata/ComicVine | comicvine v2 routes, mapping, reconciliation | read/write/provider | `db::checkout` for DB phases; provider errors separate |
| Dependencies/Continuity | dependencies, continuity plans, reading graph | read/write tx | `db::checkout` |

## Verification

- `native/roll-service/src/db.rs` unit tests cover transient acquire recovery,
  stale terminated-connection recovery, bounded sustained failure, transient
  vs permanent acquire classification, and a task-local deadline that shrinks
  across phases (`shared_deadline_is_not_reset_between_database_phases`,
  `scoped_deadline_bounds_a_later_acquisition_without_reset`).
- `native/roll-service/tests/db_resilience_http.rs` covers the reported rating
  PATCH recovering in the original request with durable assertion of rating
  value, one keyed event, read state, thread progress and no direct dice
  effect; a Roll-offer completion asserts the dice command, undo delta,
  pending-offer clearing and current die; a table-driven boundary test covers
  pre-write acquisition failure, a confirmed rollback under lock contention,
  and a lost-response idempotency replay. A multi-family table drives the same
  transient acquire fault through auth read, issue read, tag read and rating
  write. Sustained acquisition failure returns a bounded 503 with no event and
  no pool leak. A concurrency test drives six simultaneous authenticated reads
  against an exhausted pool and checks bounded completion with no connection
  leak; a permanent-error test confirms repeated 422 input and 404 ownership
  failures write nothing and are not relabeled as 503.
- `native/roll-service/tests/pool_recovery.rs` supplies the before/after
  measurement for the probe (medians printed by
  `checkout_probe_overhead_is_measured_and_bounded`); the new HTTP latency test
  prints `auth/me` medians with and without the canonical checkout contract.
  Local disposable-database run: recovery 4.45 ms vs raw 4.09 ms median over
  9 samples each (observation, not a cross-environment performance claim).
- CI guard `scripts/check_db_pool_bypass.mjs` prevents direct pool bypasses;
  `node scripts/generate_live_route_census.mjs --check` keeps generated router
  line evidence aligned with the changed handler registration.

## Known limitations

- Production fault injection is unsafe. Failure-path evidence is deterministic
  integration/unit coverage against the canonical disposable schema; no
  production database was contacted by these tests.
- Backend-specific scenarios (Neon-side restart/failover, provider throttling,
  DNS/TCP/TLS interruption) are not injectable in the disposable test topology.
  Equivalent tested behavior is the bounded acquire timeout, stale socket
  probe failure, sustained exhaustion, transaction lock timeout and
  idempotent replay coverage above.
- Deployed authenticated read/write smoke evidence with request IDs, exact
  deployment SHA and latency (issue #6039 A23/A30) is post-merge work. This
  document does not claim deployed acceptance before those checks run; the
  issue stays open until API-wide deployed evidence is recorded.
