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
  `db::query_one_optional`, and updated timeout sites use remaining budget
  instead of resetting full request timeout.
- **Classification**: transport/availability SQLSTATEs (`08*`, `53*`,
  `57P01/02/03`) and pre-execution transport failures map to
  `503 database_unavailable`; permanent SQL/data/constraint defects remain
  internal errors. Deadlock victims remain `DeadlockDetected` (40P01).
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

- Focused regression tests in `native/roll-service/src/db.rs` cover transient
  acquire timeout recovery, stale terminated connection recovery, and bounded
  sustained failure.
- HTTP regression `native/roll-service/tests/db_resilience_http.rs` covers the
  reported rating PATCH recovering in the original request and sustained 503.
- CI guard `scripts/check_db_pool_bypass.mjs` prevents direct pool bypasses.

## Known limitations

- Production fault injection is unsafe; failure-path evidence is deterministic
  integration/unit coverage plus authenticated production smoke evidence.
- Some module-local timeout wrappers still exist; highest-traffic paths were
  updated to `db::remaining_request_timeout`. Complete removal of per-module
  timeout resets requires follow-up refactors where safe.
