# Native OpenAPI contracts

The `v2-runtime` and `same-path-runtime` contracts are generated from Rust `serde`/`utoipa` declarations. No Python application or runtime OpenAPI endpoint exists.

**Generated files are not committed.** `v2-runtime.openapi.json`, `same-path-runtime.openapi.json`, `threads-v2.openapi.json` and everything under `frontend/src/generated/` are gitignored build outputs (owner rule: parallel PRs must not share generated files, so a route or DTO PR changes only Rust source). CI's `rust-ingress` job generates them and fails if a generator fails; frontend jobs download them and typecheck against the fresh types; the production deploy generates them before `vercel deploy`.

## Canonical generation pipeline

1. `v2-runtime.openapi.json` aggregates declared native `/api/v2/*` operations from the per-domain Rust contracts.
2. `same-path-runtime.openapi.json` describes native operations that intentionally retain v1 or unversioned method/path contracts.
3. `python-legacy.openapi.json` is a frozen compatibility-schema input for retained legacy DTOs. It is not a live Python handler.
4. `scripts/export_openapi_schema.mjs` merges those inputs into `frontend/src/generated/openapi.json`.
5. `scripts/generate_openapi_types.mjs` emits `frontend/src/generated/openapi.ts` and the thin `frontend/src/generated/nativeV2Client.ts` request-method client.

The generated client delegates to the existing `HttpClient`; it does not replace authentication refresh, CSRF, retry, or error handling.

```sh
node scripts/generate_api_artifacts.mjs             # Rust contracts + schema + types + client
node scripts/generate_api_artifacts.mjs --contracts # Rust stage only
node scripts/generate_api_artifacts.mjs --frontend  # Node stage only, from contracts on disk
```

The `frontend` pnpm `predev`/`prebuild`/`prelint`/`pretypecheck`/`pretest` hooks run
`generate_api_artifacts.mjs --ensure` (cargo when installed, otherwise the contracts a CI job
already produced), so a clean checkout builds, typechecks and tests with no manual step.

Do not hand-edit generated JSON or TypeScript, and do not commit them. The Node generator tests and frontend typecheck run against freshly generated output in CI.

## Scope and routing

`v2-runtime.openapi.json` is the aggregate of declared native v2 operations, not a claim that every ingress route has a complete utoipa declaration. The operation catalogue is derived in memory by `scripts/route_inventory.mjs` from `docs/api/route-fragments/*.json` plus the residual `docs/api/route-catalogue-baseline.json`; `vercel.json` forwards every `/api` request to the native ingress via one static catch-all.

API version is a wire-contract version, not an implementation language. Retained v1 paths are served by native Rust where the router and generated same-path contract publish them. Unknown `/api/*` requests terminate at the Rust JSON 404 fallback in production.

## Domain and historical artifacts

- `issue-v2.openapi.json` and `preferences-v1.openapi.json` are domain contract artifacts with their own Rust drift tests. The bug-report v1 contract was deleted when #5956 retired its aliases.
- `roll-bootstrap-v1.openapi.json` is a frozen historical schema from the retired Python bootstrap operation. It is provenance, not a live oracle.
- The retired Python endpoint-oracle scripts/tests and SQL transcript are historical evidence only. Current verification uses Rust contract tests, Node route/generator tests, and DB-backed HTTP tests.

See `docs/API.md`, `docs/FRONTEND_OPENAPI_TYPES.md`, and `docs/RUST_FACTORY_ENDPOINT_PATTERN.md`.
