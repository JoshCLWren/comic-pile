# Request fan-out for Roll and Queue (#4276)

Scope: the requests the browser makes for Roll, Queue, and the Read/Rate → next
Roll loop, now that the bootstrap and reading-session calls are gone (#4350,
#6684, #6685, #6686, #6689). The earlier point-in-time trace that described the
bootstrap flow lives in git history (this file before #4276 closed).

## How this is measured

`frontend/src/test/network-budget/rollQueueFanout4276.network.test.tsx` mounts
the real app routes in jsdom with a recording HTTP adapter
(`frontend/src/test/network-budget/requestLedger.ts`). The ledger records each
request's method, path, query and body exactly as emitted, and the byte length
of the JSON response body settled for it. Every flow starts as a fresh page
load with no CSRF cookie. Fixture responses are non-empty and shaped like the
real payloads, so the Queue and graph-recovery tests assert what the requests
render — ordering, counts, maintenance, covers, repair actions, cursor
continuation — not just the request rows. Byte sizes below are measured at
that transport from those fixture payloads; they pin the payload shapes this
harness exercises (two cards, two active rows, three collection pages), while
the item ceilings that bound real payloads are the server limits further down.

## Current inventory

Rows are `METHOD path?query xCount`, sorted.

**Healthy Roll reload with one snoozed series** (snooze cookie holds one id):

- `GET /api/v2/auth/csrf x1`, `GET /api/v2/auth/me x1`
- `GET /api/v2/reading-mode x1`
- `GET /api/v2/roll/die-state x1`
- `GET /api/v2/roll/eligible-issue-ids?snoozed=3532 x1`
- `GET /api/v2/roll/tagFilters x1`, `GET /api/v2/tags?search=physical x1`
- `POST /api/v2/issues/cards x1` (one bounded batch for the visible pool;
  body `{"issue_ids":[401,402]}`)
- `POST /api/v2/threads:batchGet x1` (labels for the snoozed ids only;
  body `{"thread_ids":[3532]}`)

Measured response sizes (JSON bytes): auth/csrf 29, auth/me 67, reading-mode
4, die-state 72, eligible-issue-ids 112, tagFilters 73, tags 34, issues/cards
472, threads:batchGet 79 — **942 bytes total** for the flow.

**Empty Roll, no snoozes:** the same mount without `issues/cards`,
`threads:batchGet`, or the CSRF read, since nothing is posted. Total measured
response size: **354 bytes**.

**Unhealthy graph (cycle) recovery:** the healthy mount without
`threads:batchGet`, plus one `GET /api/v2/reading-graph x1` diagnostic read
(879 bytes for the one-cycle fixture) and a second bounded
`POST /api/v2/issues/cards` batch for the cycle's exact issues (at most 80
ids: the browser scans at most the first 40 reported cycle edges for card
ids, matching the server's reported-edge budget below). The card
renders the loop, the waiting-on edge and the server's repair option;
previewing that repair is exactly one
`POST /api/v2/reading-graph/repairs x1` (268 bytes) whose body carries
`confirm:false` — the recovery flow previews without applying.

**Roll → Queue navigation:**

- `GET /api/v2/reading-graph x1` (157 bytes, healthy fixture)
- `GET /api/v2/threads?page_size=50&sort=position x1` (1281 bytes)
- `GET /api/v2/threads?collection=completed&page_size=50&sort=created x1`
  (413 bytes; carries a cursor, see below)
- `GET /api/v2/threads?collection=excluded&page_size=50&sort=created x1`
  (509 bytes)
- `POST /api/v2/issues/cards x1` (472 bytes; the one blocked row's recovery
  issue only, body `{"issue_ids":[401]}`)
- `POST /api/v2/reading-boundaries x1` (917 bytes; body names the two visible
  thread ids)
- `POST /api/v2/reading-order-groups:resolveMemberships x1` (52 bytes; same
  two ids)

Total measured response size for the Queue window: **3801 bytes**. The
rendered rows keep server cursor order (`Saga` at #1 before `Paper Girls` at
#2), show the `2 of 2 series` count, Saga's cover and series metadata, its
maintenance toggle (`Show 1 matching comic`, expanding in place with no new
request), Paper Girls' blocked boundary with the `Edit blocked prerequisite`
recovery link and its `1 of 3 mapped` Map-series repair entry, and Saga's
crossover membership. Finished series load `1 finished series loaded, more
available`; expanding and loading more sends exactly one continuation
(`page_token=completed-cursor-1`, 404 bytes) that appends the second finished
row after the first and then stops. Removed series render their group,
`4 unread preserved`, and both restore actions.

Going back to Roll from Queue adds only `GET /api/v2/reading-mode x1`.

**Read/Rate → next Roll:** "Mark read & save" sends exactly these rows:

- `GET /api/v2/roll/eligible-issue-ids?snoozed=44 x1` (the low rating snoozes
  that series, so the refresh carries it)
- `GET /api/v2/roll/tagFilters x1`
- `GET /api/v2/tags?search=physical x1`
- `PATCH /api/v2/issues/401 x1`
- `POST /api/v2/threads:batchGet x1`

Measured response size for that window: **595 bytes total**. The window has
no new CSRF read, no graph read and no Queue list. "Roll the dice" then sends
exactly `POST /api/v2/roll/offer x1`.

## Server-side bounds these flows rely on

The frontend asks within fixed ceilings; the Rust service rejects requests
outside them before any SQL. Each bound is pinned at its literal limit
(at-limit accepted, over-limit rejected) in the named tests:

- `GET /api/v2/threads` page size defaults to 50 and must be 1–200
  (`validated_page_size` in `native/roll-service/src/threads.rs`, deriving
  both the check and its error text from the one `MAX_PAGE_SIZE` constant;
  the active-queue bound is pinned over HTTP at that constant's limits —
  at-limit accepted, limit+1 and 0 rejected with 422, importing
  `MAX_PAGE_SIZE` instead of duplicating it — in
  `native/roll-service/tests/request_budget_bounds_http.rs`, alongside the
  stale and searched-collection rejections in
  `native/roll-service/tests/threads_lifecycle_http.rs`). The frontend
  sends its own page sizes from single owners (`QUEUE_PAGE_SIZE`,
  `COMPLETED_PAGE_SIZE`, `EXCLUDED_PAGE_SIZE` in
  `frontend/src/hooks/useQueue.ts` and
  `frontend/src/hooks/useCompletedThreads.ts`), which the network-budget
  spec imports instead of duplicating as literals.
- `POST /api/v2/issues/cards` accepts 1–200 issue ids
  (`validate_cards` in `native/roll-service/src/issue_service.rs`).
- `POST /api/v2/threads:batchGet` accepts at most 200 distinct thread ids
  (`native/roll-service/src/thread_summaries.rs`, HTTP coverage in
  `native/roll-service/tests/thread_summaries_batch_get_http.rs`).
- `POST /api/v2/reading-boundaries` accepts 1–200 thread ids
  (`native/roll-service/src/reading_boundary.rs`).
- `POST /api/v2/reading-order-groups:resolveMemberships` accepts at most 200
  thread ids (201 is rejected with 422 in
  `native/roll-service/tests/threads_lifecycle_http.rs`).
- Roll snooze hints (`snoozed` query, offer body) accept at most 200 ids
  (`parse_snoozed` in `native/roll-service/src/roll_resources.rs`).
- `GET /api/v2/reading-graph` reports at most 8 cycles, 40 cycle edges, 16
  repair options, 40 affected lists, 40 affected threads and 40 cyclic issue
  ids, however large the stored graph is. The caps are enforced upstream in
  the recovery analyzer
  (`native/roll-service/src/reading_constraints/recovery_bounds.rs`), not
  only in projection: adjacency, SCC traversal, per-cycle path search and
  affected-edge collection stop at checked work budgets (8192 nodes
  visited, 32768 edges followed, 4096 steps per cycle path) before the
  reported collections materialize, and the analyzer stores at most the
  8/40 reported caps itself (`project` in
  `native/roll-service/src/reading_graph.rs` re-applies the same caps as
  defense-in-depth, and repair derivation still scans at most 40 stored
  affected edges). When a traversal budget is exhausted the analysis is
  flagged truncated and containment falls back to the exact Kahn-residual
  exclusion set, so no cyclic issue becomes eligible and the diagnostic
  still renders. These caps are truncate-with-the-existing-report
  contract, not a reject. Unit tests pin the upstream stop with work
  counters — an oversized 5000-cycle graph stops at a budget while the
  internal containment set stays complete — beside the projection tests in
  `native/roll-service/src/reading_graph/cap_tests.rs`; handler-path DB
  tests pin the reported bounds over HTTP — 41 seeded cycles for the
  affected collections and one 50-issue ring for the edge cap — in
  `native/roll-service/tests/request_budget_bounds_http.rs`. The frontier
  audit likewise stops collecting before mapping: unknown-provenance
  prerequisites at 40, per-finding legacy evidence at 40 per target, list
  memberships at 40 per finding, and findings past 40 are counted without
  being built (`frontier_audit.rs`). The browser recovery
  card reconciles with the edge cap: it scans at most 40 cycle edges for
  card ids (80 issues at most, under the 200-id cards ceiling, which
  `fetchCards` also chunks), pinned in
  `frontend/src/unit/ReadingGraphProblemCard.test.tsx`.

## What the test forbids

On every flow above: no `bootstrap` or `readingSessions` call, no
`page_size=200` request, and no Queue list from Roll. Roll makes no
`reading-graph` read while the graph is healthy; Queue always reads it once,
because QueuePage mounts the reading-graph problem card. No request goes
unhandled by the fixtures.

## Not measured

- Server timing, Rust CPU and Vercel Active CPU are not measured here: this
  harness runs no Rust service or Postgres, so the byte sizes above are
  fixture payload sizes at the browser transport, not production response
  sizes or latency. No production wall time or billing measurement was taken,
  and this file claims no savings.
