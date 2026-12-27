# Operational health endpoints

ComicPile exposes a dependency-free liveness endpoint so monitoring can
distinguish process availability from database readiness.

## Production liveness

`GET /api/v2/health` is the production liveness probe. It returns HTTP 200 with
`status: "ok"`, `runtime: "rust"`, service/build/process identity fields, and the
`X-ComicPile-API-Runtime: rust` response header, without opening a PostgreSQL
connection. Production deployment smoke checks the status, source revision,
package/compiler identity and runtime marker.

The public bare `/health`, `/docs`, `/redoc` and `/openapi.json` paths return
**404 from Vercel's explicit legacy-path rule**, before the SPA fallback. They do
not start a database-backed runtime or serve the SPA shell. Use `/api/v2/health`
for production liveness, and read the
checked-in generated contracts
(`native/contracts/v2-runtime.openapi.json`,
`frontend/src/generated/openapi.json`) for the API surface.

## Local development

The native service serves `GET /api/v2/health` locally on `:8010`. It does not
touch the database, and the bare `/health` route is retired locally just as it
is in production. There is no local Swagger/ReDoc surface; the checked-in
OpenAPI contracts are the reference.

The former Python `/api/v1/health/*` probes (dependency, warmup, cache-quota,
keepalive) were retired with the Python API. There is no cache dependency in the
current runtime.

The retired `GET /api/v1/keepalive` browser heartbeat has no native route or
live caller. Do not replace it with a periodic liveness request: authenticated
navigation uses the normal API, and `ResumeRecovery` revalidates auth and
refreshes scoped data after a meaningful tab resume. The dependency-free
`/api/v2/health` probe is for operational monitoring, not database prewarming.

## Database readiness

Liveness intentionally does not prove database availability. Verify readiness
with a real request that reads data, or run the migration planner against the
same database:

```bash
MIGRATE_DATABASE_URL="postgresql://..." cargo run --locked -p comicpile-migrate -- plan
```

`plan` exits non-zero when pending migrations remain, which is the maintained
deployment gate. The CI `production-runtime-migrations` job and the
production deploy workflow use the same runner.

## Response semantics

- Production `200 ok`: the process can serve a request and reports its build/process identity.
- Local `200 {"status":"ok"}`: the standalone native process can serve a request.
- `401`: authentication is enforced on protected paths; the health route is public.
- `503` or a connection failure: the process is unavailable.

Liveness responses contain no connection strings, hostnames, credentials,
exception text, user data, or queried records. Build/process fields are
operational identity evidence, not cryptographic attestation.

## Logging

The native service emits structured `tracing` logs; set the filter with
`RUST_ROLL_LOG` (default `info`). Logs report request outcomes and bounded
error kinds without credential values. The Python-era request middleware
metrics (`Server-Timing`, performance-to-GitHub filing) no longer exist in the
runtime; `PERF_ALARM_*` variables are retained only for older deployment
configuration and have no effect on the native service.

To see where a slow request spent its time, find its `request completed` line by
`request_id`. `db_acquire_ms` (waiting for a connection), `db_probe_ms`,
`db_lock_ms`, `db_snapshot_ms`, `db_sql_ms` and `db_commit_ms` do not overlap,
and `evaluate_ms` is service CPU. A phase the request never entered is absent.
The rating save reports all of them; other routes report the shared phases
they use. A request that hits the deadline still reports its phases.

## Regression thresholds

Investigate repeated request latency or pool timeouts. The pool is bounded by
`RUST_ROLL_POOL_SIZE` (default 4, max 32) with
`RUST_ROLL_POOL_TIMEOUT_MS` (default 2000) and a per-request timeout of
`RUST_ROLL_REQUEST_TIMEOUT_MS` (default 10000). A timeout always warrants
investigation; raising a bound is not a fix for a slow query.

The browser waits 2 s longer than the default request deadline
(`API_REQUEST_TIMEOUT_MS` in `frontend/src/services/apiRequestTimeout.ts`).
This margin lets the structured 503 reach the reader before the browser stops
the request. If you raise `RUST_ROLL_REQUEST_TIMEOUT_MS`, raise the browser
timeout too, so the browser still waits longer than the server (#7944).
