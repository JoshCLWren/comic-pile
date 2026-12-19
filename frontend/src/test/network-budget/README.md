# Network-budget harness

Deterministic route-wide HTTP request budgets for public and auxiliary views.
Owned by task #4504 under parent #4499. Feature-route budgets are owned by
the per-domain specs listed in `routeInventory.ts`; the inventory guard
covers every route, so no routed view can escape request-efficiency
coverage.

## What it measures

Every request is recorded at the **axios adapter boundary** after request
interceptors (auth headers, retry, refresh) and before the response interceptor
unwraps the payload. The app's real axios singleton, interceptors, providers,
`AppRoutes`, route guards, and React Query options stay in place; only the
terminal network adapter is replaced.

A recorded row is `METHOD /api/path?sorted-query xCOUNT`:

```text
GET /api/v2/auth/me x1
GET /api/v2/releases?limit=20&offset=0 x1
```

Query keys and values are sorted, so parameter order never changes a budget.

## Files

| File | Purpose |
| --- | --- |
| `requestLedger.ts` | Adapter recorder, canonical rows, duplicate/unhandled detection |
| `appNetworkHarness.tsx` | Mounts real `AppRoutes` + providers with stub transport |
| `appNetworkProbes.tsx` | Auth-status, router-location, and navigate bridges |
| `routeInventory.ts` | Single audited route table, checked against the route declarations |
| `routeBudgets.ts` | Exact cold-mount budgets per public/auxiliary route |
| `publicRoutes.network.test.tsx` | Public routes, redirects, 404, demo |
| `auxiliaryRoutes.network.test.tsx` | Authenticated shell, glossary, what's-new |
| `authTransitions.network.test.tsx` | Login/logout, cross-account cache isolation |
| `routeInventory.test.ts` | Fails when the route declarations and the inventory diverge |
| `rollQueueFanout4276.network.test.tsx` | #4276 Roll/Queue request + response-size budgets and rendered semantics |
| `rollQueueFanout4276.fixtures.ts` | Non-empty Roll/Queue payload fixtures for the #4276 spec |

## Adding a route

1. Declare it in the matching `frontend/src/routes/*Routes.ts` fragment.
2. Add the same path to `AUDITED_ROUTES` in `routeInventory.ts` with its auth
   class and the spec that measures its requests (`spec`, relative to
   `frontend/src/`).
3. Add its exact cold-mount rows to `routeBudgets.ts` and a focused spec when
   the route is public/auxiliary; feature routes point at their domain budget
   spec.
4. The parity test fails until the inventory row and its spec exist.

## Conventions

- Exact counts only; no timings, snapshots, or retry suppression.
- Measure one UI action per window with `perform()` / `navigate()`; never
  assert a whole session as one number.
- Determinism by construction: `appNetworkHarness.tsx` imports every route
  chunk once at module load, so `React.lazy` never waits on a cold transform.
  `settle()` flushes event-loop turns (a macrotask boundary drains microtasks)
  until one full turn changes nothing observable: requests, in-flight count,
  auth status, route, and rendered text. `settleUntil(condition, description)`
  waits on an explicit observable such as the redirect target. There are no
  timeouts, retries, or fixed "settle N turns" windows; the flush cap is only a
  runaway-loop failure guard. A flaky test here is deleted and redesigned this
  way, never patched with longer waits.
- Do not add private HTTP caching, feature flags, or disabled tests to make a
  budget pass. Fix the caller or record an allocated shared-file request.
- StrictMode, warm navigation, focus/visibility, redirect, and cross-account
  behavior must remain covered when a budget changes.
