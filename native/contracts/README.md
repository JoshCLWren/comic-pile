# Native OpenAPI contracts

The `v2-runtime` and `same-path-runtime` contracts are generated from Rust `serde`/`utoipa` declarations. No Python application or runtime OpenAPI endpoint exists.

**One generated file is committed:** `frontend/src/generated/openapi.json` is the canonical merged OpenAPI snapshot (issue #6751). `v2-runtime.openapi.json`, `same-path-runtime.openapi.json`, `threads-v2.openapi.json`, `frontend/src/generated/openapi.ts` and `frontend/src/generated/nativeV2Client.ts` remain gitignored build outputs. CI's `rust-ingress` job regenerates the Rust contracts and fails if the committed snapshot drifted; frontend jobs derive the TypeScript artifacts from the snapshot; the production deploy does the same before `vercel deploy`.

## Canonical generation pipeline

1. `v2-runtime.openapi.json` aggregates declared native `/api/v2/*` operations from the per-domain Rust contracts.
2. `same-path-runtime.openapi.json` describes native operations that intentionally retain v1 or unversioned method/path contracts.
3. `python-legacy.openapi.json` is a frozen compatibility-schema input for retained legacy DTOs. It is not a live Python handler.
4. `scripts/export_openapi_schema.mjs` merges those inputs into `frontend/src/generated/openapi.json`, including the native operation membership the request client needs.
5. `frontend/scripts/generate-api-types.mjs` reads only that snapshot and emits `frontend/src/generated/openapi.ts` plus the thin `frontend/src/generated/nativeV2Client.ts` request-method client.

The generated client delegates to the existing `HttpClient`; it does not replace authentication refresh, CSRF, retry, or error handling.

```sh
pnpm run generate:api-contract # Rust contracts + committed snapshot + types/client
pnpm run generate:api-types    # Node-only types/client from the committed snapshot
node scripts/generate_api_artifacts.mjs --contracts # Rust contracts only
node scripts/check_openapi_snapshot.mjs             # exact-head drift guard
```

The `frontend` pnpm pre-hooks run `frontend/scripts/ensure-api-artifacts.mjs`, which is Node-only and regenerates the untracked TypeScript artifacts only when the snapshot or generator inputs changed. A clean checkout needs no Cargo, backend, database or downloaded CI artifact.

Do not hand-edit the snapshot or generated TypeScript. On a snapshot merge conflict, regenerate from the merged Rust source with `pnpm run generate:api-contract`; never hand-merge JSON. The snapshot drift test and frontend typecheck run in CI.

## Scope and routing

`v2-runtime.openapi.json` is the aggregate of declared native v2 operations, not a claim that every ingress route has a complete utoipa declaration. `docs/api/v2-route-inventory.json` is the generated operation/caller/ingress inventory; its `full_surface` section also records retained compatibility operations and the native catch-all.

API version is a wire-contract version, not an implementation language. Retained v1 paths are served by native Rust where the router and generated same-path contract publish them. Unknown `/api/*` requests terminate at the Rust JSON 404 fallback in production.

## Domain and historical artifacts

- `issue-v2.openapi.json`, `bug-reports-v1.openapi.json`, and `preferences-v1.openapi.json` are domain contract artifacts with their own Rust drift tests.
- `roll-bootstrap-v1.openapi.json` is a frozen historical schema from the retired Python bootstrap operation. It is provenance, not a live oracle.
- The retired Python endpoint-oracle scripts/tests and SQL transcript are historical evidence only. Current verification uses Rust contract tests, Node route/generator tests, and DB-backed HTTP tests.

See `docs/API.md`, `docs/FRONTEND_OPENAPI_TYPES.md`, and `docs/RUST_FACTORY_ENDPOINT_PATTERN.md`.
