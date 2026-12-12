# Comic Pile API documentation

## Overview

ComicPile's API is a same-origin HTTP/JSON surface served by native Rust. The
browser client uses the `/api` prefix; local development can also address the
standalone service directly.

- **Browser base URL:** same-origin `/api` (locally `http://localhost:5173/api`).
- **Standalone local service:** `http://127.0.0.1:8010`.
- **Content type:** `application/json`.
- **Authentication:** bearer access token, HttpOnly refresh cookie, and a
  double-submit CSRF cookie/header for authenticated state-changing requests.
- **Production ingress:** the deploy workflow generates Rust-only ingress for
  `/api/*`; unknown API paths return a Rust JSON 404.

There is no deployed FastAPI application, Python reverse proxy, Swagger UI,
ReDoc page, or runtime `/openapi.json` endpoint.

## Sources of truth

Use these generated and code-coupled sources instead of a hand-maintained route
table:

1. `native/roll-service/src/routes/<family>.rs` (inner router `mount` and Vercel
   allowlist `ingress` per family) plus `api/native_api.rs` (the Vercel entrypoint
   and its few non-dispatch exceptions) — the actual Axum route registries.
2. `native/contracts/v2-runtime.openapi.json` — the native runtime contract.
3. `native/contracts/same-path-runtime.openapi.json` — native operations that
   intentionally retain v1 or unversioned method/path contracts.
4. `native/contracts/python-legacy.openapi.json` — a frozen schema input for
   legacy compatibility DTOs; it is not a live Python handler.
5. `frontend/src/generated/openapi.json` (committed) and
   `frontend/src/generated/openapi.ts` (generated) — the merged client contract.
6. `frontend/src/services/` — actual first-party callers.
7. `docs/api/v2-route-inventory.json` — the generated v2 runtime/caller
   inventory. Its `full_surface` section covers the cutover inventory, not every
   native compatibility route.

See [native contract generation](../native/contracts/README.md) and
[frontend OpenAPI types](FRONTEND_OPENAPI_TYPES.md). When narrative and generated
contracts disagree, treat the mismatch as a defect to repair, not permission to
invent a route.

## Versioning and runtime

- Add new client resources under `/api/v2/*`.
- Retained v1 and unversioned operations run in native Rust only where the route
  registry and generated contracts still publish them.
- A URL's `v1`/`v2` segment identifies a contract version, not an implementation
  language. Do not infer runtime from the path.
- Do not redirect a retained v1 operation to v2 merely to reach a different
  implementation. A URL change is a separate API decision.

Auth is published only under `/api/v2/auth/*`. The former `/api/v1/auth/*` and
bare `/api/auth/*` aliases were retired in #4549 after caller proof: they are no
longer registered at the router or ingress and return a JSON 404. All first-party
browser, operational and test callers use canonical v2.

## Current route families

This is a navigation guide, not an exhaustive operation list. Request and
response schemas, bounds, and status codes come from the generated contracts.

| Area | Current operations |
| --- | --- |
| Health | `GET /api/v2/health` (public process liveness) |
| Auth | `POST /api/v2/auth/register`, `login`, `refresh`, `logout`, `forgot-password`, `reset-password`; `GET /api/v2/auth/csrf`, `me` |
| Queue | `GET /api/v2/threads` (active queue by default; `collection=completed|excluded|stale` filtered reads; `order_by` aliases `sort`; stale uses `days` horizon + stable keyset cursor and canonical eligibility projection); `GET`/`PATCH /api/v2/queue-entries/{thread_id}`; `POST /api/v2/queue-orders`; per-thread exclude/restore and reactivate use the v2 resources described below |
| Threads and issues | `GET /api/v2/threads/{thread_id}` for thread detail; per-thread exclude/restore and reactivate use the v2 resources described below; completed/excluded/stale reads are served by `GET /api/v2/threads?collection=...`; retained v1 Thread operations are the `set-pending` write and the #5707 action dispatcher; issue creation at `POST /api/v2/threads/{thread_id}/issues`; ordering at `PUT /api/v2/threads/{thread_id}/issue-order`; issue cards and direct read/rate at `POST /api/v2/issues/cards` and `PATCH /api/v2/issues/{issue_id}` |
| Roll | `GET /api/v2/roll/bootstrap`; `POST /api/v2/roll/offer`, `override`, `dice-command`, `reset`, `unsnooze`, `dismiss-pending`, `switch-prerequisite`; `GET /api/v2/roll/die-state`, `eligible-issue-ids` |
| Reading Lists | `GET`/`POST /api/v2/reading-lists`; list CRUD, `reader`, export, issue candidates, overlap decisions, and adoption commits under `/api/v2/reading-lists/{list_id}/...` |
| Reading constraints | `POST /api/v2/reading-boundaries`; `GET`/`PUT /api/v2/reading-mode`; reading-mode suggestion/dismissal resources |
| Dependencies | Writes and blocked-list reads under `/api/v2/dependencies...`; retained thread-dependency reads in the same-path contract |
| Reading history | Canonical AIP-122 collection `GET`/`POST /api/v2/readingSessions` (List/Create), `GET /api/v2/readingSessions/{session_id}` (event-derived Get), `/{session_id}/details` and `/{session_id}/snapshots`; undo snapshots and restore under `/api/v2/undo/{session_id}/snapshots...` |
| Continuity plans | Canonical plan CRUD, reader/recovery, release sources, and projection under `/api/v2/continuity-plans...`; retained project-preview and continuity-rule paths in the same-path contract |
| ComicVine and CBL | Search, resolve, series import/status/roster, issue import, identity, and metadata correction resources under `/api/v2/comicvine...`; canonical shared-catalog reads are `GET /api/v2/cblSources` (`filter`, `order_by`, `page_size`, `page_token`), `GET /api/v2/cblSources/{source_id}`, and `GET /api/v2/cblOccurrences?filter=...`; retained CBL adoption previews under `/api/v1/issue-identity/...`; commits use `/api/v2/reading-lists/{list_id}/adoption-commits` |
| Creators, tags, releases | Creator reads under `/api/v2/creators...`; tag CRUD/usage/effective tags/assignments under `/api/v2/tags...`; `GET /api/v2/releases` plus retained release operations in the same-path contract |
| Feedback | Canonical AIP-133 Create `POST /api/v2/bugReports` (201 with AIP-122 `name` = `bugReports/<issue number>`, stable `id`, `issue_url`; no `Location` header because the collection has no Get method); the retained `/api/v1/bug-reports/` and `/api/bug-reports/` aliases are not v2 spellings and are retired by #5956 after authenticated production proof |
| Demo | `GET /api/v2/demo-roll` (public fabricated fixture, no database reads or writes) |

### Thread lifecycle v2 mapping

The three legacy `/api/v1/threads` lifecycle writers are retired (#5934) and
return the native JSON 404. Their canonical replacements are:

- Per-thread exclude: `POST /api/v2/queue-exclusions` with `source` omitted (manual exclusion, no exclusion group).
- Per-thread restore: the existing `POST /api/v2/queue-exclusions/restore`.
- Reactivate: `POST /api/v2/threads/{thread_id}:reactivate {issues_to_add}`.

### Thread list filtered reads (v2)

`GET /api/v2/threads` supports `collection=active|completed|excluded|stale`
(default `active`). `order_by` is an alias of `sort`; `page_size`/`page_token`
use the existing bounded page contract. For `collection=stale`, `days` sets the
stale horizon (1-3650, default 30) and results use a stable keyset cursor with
the canonical Option E eligibility projection (stored `is_blocked` is not
authoritative). Out-of-range `days` is rejected with 422 before the horizon is
narrowed to the `int4` SQL bind.

`collection=excluded` is not a plain status filter: it enumerates excluded
threads through the authoritative queue-exclusion resource semantics and
includes bulk exclusion provenance (`queue_exclusion_group`) when present.

The v1 Thread detail, completed, excluded and stale reads are retired (#5972)
and return the native JSON 404. The retained v1 Thread surface is the
`POST /api/v1/threads/{thread_id}/set-pending` write plus the #5707
migrate/current-issue action dispatcher.

An AIP-122 rename of the `queue-exclusions` collection is out of scope for #5704.

### Retired or absent surfaces

- `POST /api/v1/threads/{thread_id}/exclude`, `/restore` and
  `POST /api/v1/threads/reactivate` are retired (#5934); the v2 queue-exclusion
  and thread reactivate resources above are the only writers.
- `GET /api/v1/threads/{thread_id}`, `GET /api/v1/threads/completed/threads`,
  `GET /api/v1/threads/excluded/threads` and `GET /api/v1/threads/stale` are
  retired (#5972); use `GET /api/v2/threads/{thread_id}` and
  `GET /api/v2/threads?collection=completed|excluded|stale`.
- `POST /api/v1/roll/` and `POST /api/roll/` are retired. Roll mutations use the
  v2 resources above.
- `POST /api/v1/rate/` and `POST /api/rate/` are retired. Direct issue read/rate
  uses `PATCH /api/v2/issues/{issue_id}`.
- `GET /api/v1/sessions/`, `GET /api/v1/sessions/{id}`, and their unversioned
  aliases are retired. Use the v2 reading-session details/snapshots resources.
- `GET /api/v2/reading-boundaries/{thread_id}` is retired. The canonical boundary
  operation is the bounded `POST /api/v2/reading-boundaries` batch.
- `GET /api/v1/analytics/metrics` and `GET /api/v2/analytics/metrics` are not
  registered in the service router. The frontend `/analytics` route redirects to
  `/`.
- Admin JSON/CSV import/export endpoints are absent. Database backup and restore
  are operator procedures in [DATABASE_SAVE_LOAD.md](DATABASE_SAVE_LOAD.md).
- The former `/docs`, `/redoc`, `/openapi.json`, and bare `/health` URLs return
  404 from Vercel's explicit legacy-path rule before the SPA fallback.

## Authentication and CSRF

Login returns an access token and sets the refresh cookie. The browser sends the
access token as `Authorization: Bearer ...`. Before an authenticated POST, PUT,
PATCH, or DELETE, fetch `GET /api/v2/auth/csrf` and send the returned token in both
the `csrf_token` cookie and `X-CSRF-Token` header. The refresh cookie alone is not
sufficient for a state-changing request.

Ownership failures return `404` without confirming another reader's resource.
Missing or invalid credentials return `401`; missing or mismatched CSRF returns
`403`.

## Reading List and Roll behavior

Reading Lists are the canonical reader-owned sequence. Natural issue position,
strict/loose list mode, list-local gates, and explicitly reader-authored
prerequisites determine availability. Historical/converted dependency rows are
audit evidence, not execution authority. See
[READING_LIST_RUNTIME.md](READING_LIST_RUNTIME.md) for modes, overlap decisions,
exclusions, and the recorded setting-off discrepancy.

The product target is sessionless Roll with browser-owned pending state
([#4405](https://github.com/JoshCLWren/comic-pile/issues/4405)). Current native
compatibility behavior still initializes six-hour server sessions and stores
pending selection in PostgreSQL. `POST /api/v2/readingSessions` performs that
initialization; `GET /api/v2/roll/bootstrap` is read-only and returns
`404 No active session` until it exists. This server-session boundary is a
recorded discrepancy, not the intended final contract. The Roll pool takes the
first `die` eligible series after excluding this browser's temporary snoozes,
replenishing from deeper eligible queue ranks (#6029).

Direct manual Read/Rate uses `PATCH /api/v2/issues/{issue_id}` with
`source: "direct"` (or omitted). It is allowed for any exact owned issue and does
not step the die or apply Roll queue advancement. A direct unread can reactivate
a completed Thread and assign a queue position. Only a completion with
`source: "roll_offer"` applies Roll rating effects.

## Errors and ownership

- Validation failures use the generated operation's documented status and JSON
  `detail` body; there is no universal Pydantic-style 422 array.
- Core Reading List writes currently return `409` with a plain cycle detail (see
  the reconciliation gaps below).
- Missing and foreign-owned resources return `404`.
- Authentication failures return `401`; CSRF failures return `403`.
- Never log or return credentials, SQL, reset tokens, provider secrets, or raw
  upstream error payloads.

## Configuration

The Vercel entrypoint reads `RUST_ROLL_DATABASE_URL` or `DATABASE_URL`,
`RUST_ROLL_JWT_SECRET` or `SECRET_KEY`, and defaults `RUST_ROLL_ENV` to
`production`. The standalone binary uses `Config::from_env` and requires
`RUST_ROLL_DATABASE_URL` and `RUST_ROLL_JWT_SECRET`; it does not normalize
SQLAlchemy URL prefixes. Both paths share the bounded pool/timeout settings.

`CORS_ORIGINS` and `SESSION_GAP_HOURS` are not read by the current native
configuration. The reading-session gap is fixed by `SessionPolicy::default()`.
The dice ladder is `[2, 4, 6, 8, 10, 12, 20]`, with d6 as the default; native Roll
rating steps use the 4.0 threshold. See
`native/roll-service/src/config.rs` for the exact settings.

## Regeneration and validation

```sh
pnpm run generate:api-contract # Rust contracts + committed snapshot + types/client
pnpm run generate:api-types    # Node-only types/client from the committed snapshot
node scripts/generate_api_artifacts.mjs --contracts # Rust contracts only
node scripts/check_openapi_snapshot.mjs             # exact-head drift guard
```

The `frontend` pnpm pre-hooks run `frontend/scripts/ensure-api-artifacts.mjs`, a
Node-only ensure/check that caches on unchanged inputs. A clean checkout needs no
Cargo, backend, database or downloaded CI artifact.

`frontend/src/generated/openapi.json` is the single committed OpenAPI snapshot
(issue #6751). The TypeScript types and native client are gitignored build
outputs. CI regenerates the contracts from Rust and fails when the snapshot
drifted. Do not edit generated JSON or TypeScript; on conflict regenerate with
`pnpm run generate:api-contract` from the merged Rust source.

## Recorded reconciliation gaps

These are known discrepancies, not supported API guidance:

- Core Reading List POST/PUT cycle failures return HTTP `409` with a plain
  `detail`, while the frontend builder still expects a structured HTTP `422`
  `reading_list_cycle` payload. This requires a focused runtime/frontend contract
  repair; documentation must not legitimize either side silently.
- Roll offer and bootstrap always load the canonical eligibility snapshot even
  when the rollout setting is off. The setting changes some projections but does
  not restore the documented stored-`is_blocked` Roll fallback. This contradicts
  the intended setting-off behavior and remains a runtime handoff.
- The retired v1 session list/get callers were removed under #4343. #5708 adds
  the event-derived canonical collection (`GET /api/v2/readingSessions`,
  `GET /api/v2/readingSessions/{session_id}`) without server session lifetime or
  pending state, and moves the existing create/details/snapshot reads onto the
  same lowerCamelCase resource. `frontend/src/services/api-sessions.ts` owns those
  reads; History still uses `/api/v2/activity` for its event stream. Retired v1
  paths are not reintroduced as current guidance.
- Earlier documentation referred to a separate `api/native_issue.rs` ingress. <!-- docs-path-check: ignore -->
  Current `main` builds only `api/native_api.rs`; bot-owned route outputs are
  regenerated from the route fragments. Do not hand-edit generated route outputs.
