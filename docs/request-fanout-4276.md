# Request fan-out for Roll and Queue (#4276)

Scope: the requests the browser makes for Roll, Queue, and the Read/Rate → next
Roll loop, now that the bootstrap and reading-session calls are gone (#4350,
#6684, #6685, #6686, #6689). The earlier point-in-time trace that described the
bootstrap flow lives in git history (this file before #4276 closed).

## How this is measured

`frontend/src/test/network-budget/rollQueueFanout4276.network.test.tsx` mounts
the real app routes in jsdom with a recording HTTP adapter and pins the exact
request rows for each flow. Every flow starts as a fresh page load with no CSRF
cookie. The rows are what the frontend sends; the responses are fixtures, so
this file records request counts, not server timing or response sizes.

## Current inventory

Rows are `METHOD path?query xCount`, sorted.

**Healthy Roll reload with one snoozed series** (snooze cookie holds one id):

- `GET /api/v2/auth/csrf x1`, `GET /api/v2/auth/me x1`
- `GET /api/v2/reading-mode x1`
- `GET /api/v2/roll/die-state x1`
- `GET /api/v2/roll/eligible-issue-ids?snoozed=3532 x1`
- `GET /api/v2/roll/tagFilters x1`, `GET /api/v2/tags?search=physical x1`
- `POST /api/v2/issues/cards x1` (one bounded batch for the visible pool)
- `POST /api/v2/threads:batchGet x1` (labels for the snoozed ids only)

**Empty Roll, no snoozes:** the same mount without `issues/cards`,
`threads:batchGet`, or the CSRF read, since nothing is posted.

**Unhealthy graph (cycle) recovery:** the healthy mount without
`threads:batchGet`, plus one `GET /api/v2/reading-graph x1` diagnostic read.

**Roll → Queue navigation:**

- `GET /api/v2/reading-graph x1`
- `GET /api/v2/threads?page_size=50&sort=position x1`
- `GET /api/v2/threads?collection=completed&page_size=50&sort=created x1`
- `GET /api/v2/threads?collection=excluded&page_size=50&sort=created x1`
- `POST /api/v2/reading-boundaries x1` (one batch for the visible rows)
- `POST /api/v2/reading-order-groups:resolveMemberships x1`

Going back to Roll from Queue adds only `GET /api/v2/reading-mode x1`.

**Read/Rate → next Roll:** "Mark read & save" sends exactly these rows:

- `GET /api/v2/roll/eligible-issue-ids?snoozed=44 x1` (the low rating snoozes
  that series, so the refresh carries it)
- `GET /api/v2/roll/tagFilters x1`
- `GET /api/v2/tags?search=physical x1`
- `PATCH /api/v2/issues/401 x1`
- `POST /api/v2/threads:batchGet x1`

That window has no new CSRF read, no graph read and no Queue list. "Roll the
dice" then sends exactly `POST /api/v2/roll/offer x1`.

## What the test forbids

On every flow above: no `bootstrap` or `readingSessions` call, no
`page_size=200` request, and no Queue list from Roll. Roll makes no
`reading-graph` read while the graph is healthy; Queue always reads it once,
because QueuePage mounts the reading-graph problem card. No request goes
unhandled by the fixtures.

## Not measured

- Response sizes and server timing need the Rust service and Postgres, which
  this harness does not run, so none are recorded here.
- No production wall time, Rust CPU, or Vercel Active CPU measurement was taken.
  Request counts are not billing measurements, and this file claims no savings.
