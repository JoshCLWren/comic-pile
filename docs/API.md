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

1. `native/roll-service/src/routes/<family>.rs` (`mount` per family) — the single
   application route registry. `api/native_api.rs` (the Vercel entrypoint)
   registers only its few database-free exceptions (health/metrics/demo) and
   delegates every other `/api/*` request to the router built from `mount`
   (#6754); there is no second ingress registry.
2. `frontend/src/generated/openapi.json` — the committed canonical OpenAPI snapshot exported from the handler-coupled Rust router (`pnpm run generate:api-contract`).
3. `frontend/src/generated/openapi.ts` — generated TypeScript types rendered from that snapshot (`pnpm run generate:api-types`, Node only).
4. `frontend/src/services/` — actual first-party callers.
5. `docs/api/route-fragments/*.json` plus
   `docs/api/route-catalogue-baseline.json` — the reviewed operation
   catalogue, derived in memory by `scripts/route_inventory.mjs` (no
   generated inventory is committed, #6752). `vercel.json` forwards every
   `/api` request to the single Rust function via one static catch-all.
   A large family is split into one fragment per sub-resource that share its
   `family` name, such as `threads-collection.json`, `threads-resource.json`
   and `threads-issues.json` (#6894), so parallel changes to different
   sub-resources touch different files. Declare the family's
   `owned_path_patterns` once, in its collection fragment.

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
| Roll | `POST /api/v2/roll/offer`, `dice-command`, `reset`, `unsnooze`, `switch-prerequisite`; `GET /api/v2/roll/die-state`, `eligible-issue-ids` |
| Reading Lists | `GET`/`POST /api/v2/reading-lists`; list CRUD, `reader`, export, issue candidates, overlap decisions, and adoption commits under `/api/v2/reading-lists/{list_id}/...` |
| Reading constraints | `POST /api/v2/reading-boundaries`; `GET`/`PUT /api/v2/reading-mode`; reading-mode suggestion/dismissal resources |
| Dependencies | Writes and blocked-list reads under `/api/v2/dependencies...`; retained thread-dependency reads in the same-path contract |
| Reading history | Chronological durable history is `GET /api/v2/activity`; exact issue-create/Edit Series correction is the sessionless `POST /api/v2/undo/snapshots/{snapshot_id}/restore` (#3230) |
| ComicVine and CBL | Search, resolve, series import/status/roster, issue import, identity, and metadata correction resources under `/api/v2/comicvine...`; canonical shared-catalog reads are `GET /api/v2/cblSources` (`filter`, `order_by`, `page_size`, `page_token`), `GET /api/v2/cblSources/{source_id}`, and `GET /api/v2/cblOccurrences?filter=...`; retained CBL adoption previews under `/api/v1/issue-identity/...`; commits use `/api/v2/reading-lists/{list_id}/adoption-commits` |
| Creators, tags, releases | Creator reads under `/api/v2/creators...`; tag CRUD/usage/effective tags/assignments under `/api/v2/tags...`; `GET /api/v2/releases` plus retained release operations in the same-path contract |
| Feedback | Canonical AIP-133 Create `POST /api/v2/bugReports` (201 with AIP-122 `name` = `bugReports/<issue number>`, stable `id`, `issue_url`; no `Location` header because the collection has no Get method); #5956 retired the `/api/v1/bug-reports/` and `/api/bug-reports/` aliases, which now return the Rust JSON 404 |
| Demo | `GET /api/v2/demo-roll` (public fabricated fixture, no database reads or writes) |

### Thread lifecycle v2 mapping

The three legacy `/api/v1/threads` lifecycle writers are retired (#5934) and
return the native JSON 404. Their canonical replacements are:

- Per-thread exclude: `POST /api/v2/queue-exclusions` with `source` omitted (manual exclusion, no exclusion group).
- Per-thread restore: the existing `POST /api/v2/queue-exclusions/restore`.
- Stop reading one exact series while others continue: `POST /api/v2/queue-exclusions:stopReadingSeries` `{thread_id, scope?, comicvine_volume_id?}` (#6744). One transaction creates the durable collection exclusion (sole confirmed volume, else the exact thread), personally skips only the abandoned unread list entries, removes the affected active threads from the queue, and strictly validates the projected graph before commit. Abandoned prerequisite nodes are bypassed by the canonical evaluator with incoming-to-outgoing ordering retained; stored dependencies, read issues, ratings and events are untouched. The response names the effective scope, affected threads/lists, abandoned issues and bypassed stored prerequisites. It is idempotent, including after manual list skips or queue removal. Clients must invalidate queue/Roll/list queries after a successful call.
- Resume one stopped series: `POST /api/v2/queue-exclusions:resumeReadingSeries` `{thread_id}` (#6744). Removes only the exclusion rows attributable to that exact thread — thread-scoped rows by thread id, and volume rows only when a stop-reading call created them (recorded as `origin_thread_id`) — restores only that thread, and preserves personal list skips and all history. A volume row that predates stop-reading is retained, as is a stop-created row still shared with sibling threads that remain excluded (both reported as `volume_exclusion_retained`); the shared stop-created row is removed when the last excluded sibling resumes.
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
- `GET /api/v2/roll/bootstrap` and `POST /api/v2/readingSessions` (session
  initialization) are retired (#4299); neither is registered in the router,
  ingress or contracts, and both return the Rust JSON 404. The Roll page reads
  die-state, eligible-issue-ids and issue cards instead, and a Roll write that
  needs a reading session initializes one itself server-side (#6497). See
  [RUST_ROLL_BOOTSTRAP_CONTRACT.md](RUST_ROLL_BOOTSTRAP_CONTRACT.md).
- The read-only `GET /api/v2/readingSessions` list/get/details/snapshots reads
  and `GET /api/v2/undo/{session_id}/snapshots` are retired (#5886) with no
  compatibility alias and return the Rust JSON 404; chronological history is
  `GET /api/v2/activity`. Exact issue-create/Edit Series correction is the
  sessionless `POST /api/v2/undo/snapshots/{snapshot_id}/restore` (#3230).
  The legacy session-keyed
  `POST /api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore` is
  deleted (#3230) and returns the Rust JSON 404 at the ingress.
- `POST /api/v1/rate/` and `POST /api/rate/` are retired. Direct issue read/rate
  uses `PATCH /api/v2/issues/{issue_id}`.
- `GET /api/v1/sessions/`, `GET /api/v1/sessions/{id}`, and their unversioned
  aliases are retired. Use `GET /api/v2/activity` for chronological history;
  there is no v2 reading-session replacement (#5886 retired those reads too).
- `GET /api/v2/reading-boundaries/{thread_id}` is retired. The canonical boundary
  operation is the bounded `POST /api/v2/reading-boundaries` batch.
- The Reading Plan API is retired (#3678): the `/api/v2/continuity-plans...`
  CRUD, membership, reader, recovery, dependency and release-source operations
  and `/api/v2/reading-plan-sync/...` return the Rust JSON 404. Canonical reading
  and queue evaluation live under Reading Lists, and release subscriptions are
  `GET`/`POST /api/v2/releases/sources`, `GET /api/v2/releases/sources/candidates`,
  `PATCH`/`DELETE /api/v2/releases/sources/{source_id}`, `GET
  /api/v2/releases/sync/status` and `POST /api/v2/releases/sync/runs`. The
  legacy `/api/v1/continuity-rules...` operations and
  `/api/v1/continuity-plans/{plan_id}/reading-orders/project-preview` are also
  absent and return the Rust JSON 404.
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
([#4405](https://github.com/JoshCLWren/comic-pile/issues/4405)). Pending
selection is browser-owned (#4350), and there is no server-side Roll bootstrap
or session-initialization route: `GET /api/v2/roll/bootstrap` and
`POST /api/v2/readingSessions` were retired by #4299 (see
[RUST_ROLL_BOOTSTRAP_CONTRACT.md](RUST_ROLL_BOOTSTRAP_CONTRACT.md)) and return
the Rust JSON 404. The Roll page reads `GET /api/v2/roll/die-state`,
`GET /api/v2/roll/eligible-issue-ids` and `POST /api/v2/issues/cards`; Roll
pending state and reading mode are event-derived, so no client or server
session object is initialized. Durable reading history is the owner-scoped
`events` stream; `GET /api/v2/readingSessions` was retired by #5886. The Roll pool takes the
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
configuration; reading-session storage was retired by #5886.
The dice ladder is `[2, 4, 6, 8, 10, 12, 20]`, with d6 as the default. A native
Roll rating at or above the reader's liked threshold steps the die down and moves
the series to the front. The threshold is a per-reader preference
(`liked_threshold` on `GET`/`PATCH /api/v2/users/me/preferences`, 0.5 to 5.0 in
steps of 0.5, default 4.0). Deep Cut and Finish Him! faces show on the die only
for a reader who turns them on (`special_faces_enabled` on the same route, a JSON
boolean, default false). With the switch off, the offer and the eligible face plan
hold comic and Roll Again faces only. See `native/roll-service/src/config.rs` for
the exact settings.

## Regeneration and validation

```sh
pnpm run generate:api-contract  # needs cargo: Rust contracts -> committed openapi.json snapshot + types + client
pnpm run generate:api-types     # Node only: openapi.ts from the committed snapshot
pnpm run check:api-contract     # needs cargo: fail unless the committed snapshot matches the Rust router
```

The `frontend` pnpm `predev`/`prebuild`/`prelint`/`pretypecheck`/`pretest` hooks run
`generate_api_artifacts.mjs --ensure`, which uses Node only and skips work when the snapshot
and generators are unchanged, so a clean checkout builds, typechecks and tests without Rust.

Only the snapshot `frontend/src/generated/openapi.json` is committed; the other
generated files are gitignored build outputs. CI's drift guard regenerates the
snapshot from Rust, and the frontend typecheck runs against types rendered from it.
Never hand-edit the generated JSON or TypeScript, or hand-merge the snapshot.

## Recorded reconciliation gaps

These are known discrepancies, not supported API guidance:

- Core Reading List POST/PUT cycle failures return HTTP `409` with a plain
  `detail`, while the frontend builder still expects a structured HTTP `422`
  `reading_list_cycle` payload. This requires a focused runtime/frontend contract
  repair; documentation must not legitimize either side silently.
- Roll offer and the scoped eligible-issue-ids read load the canonical
  eligibility snapshot even when the rollout setting is off. The setting
  changes some projections but does not restore the documented
  stored-`is_blocked` Roll fallback. This contradicts the intended setting-off
  behavior and remains a runtime handoff.
- The retired v1 session list/get callers were removed under #4343. #5708 adds
  the event-derived canonical collection (`GET /api/v2/readingSessions`,
  `GET /api/v2/readingSessions/{session_id}`) without server session lifetime or
  pending state, and moves the existing details/snapshot reads onto the
  same lowerCamelCase resource. The former create (session-initialization)
  operation was retired by #4299, and #5886 retired the whole read-only
  collection with its session page; all return the JSON 404. History uses
  `/api/v2/activity` for its event stream. Retired v1 and v2 session paths are
  not reintroduced as current guidance.
- Earlier documentation referred to a separate `api/native_issue.rs` ingress. <!-- docs-path-check: ignore -->
  Current `main` builds only `api/native_api.rs`; the static catch-all in
  `vercel.json` forwards every `/api` request there and Axum owns routing.
