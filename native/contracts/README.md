# Native OpenAPI contracts

The `v2-runtime` and `same-path-runtime` contracts are generated from Rust `serde`/`utoipa` declarations. No Python application or runtime OpenAPI endpoint exists.

**One generated file is committed: the snapshot `frontend/src/generated/openapi.json`** (#6751, the owner's narrow exception to the rule that parallel PRs must not share generated files). `v2-runtime.openapi.json`, `same-path-runtime.openapi.json`, `threads-v2.openapi.json`, `frontend/src/generated/openapi.ts` and `frontend/src/generated/nativeV2Client.ts` stay gitignored build outputs. A Rust route or DTO change regenerates the snapshot with `pnpm run generate:api-contract` in the same PR. CI's `rust-ingress` job regenerates it from Rust and fails unless the committed file matches; frontend jobs render the types from the snapshot with Node only; the production deploy runs the same drift check before `vercel deploy`. On a merge conflict in the snapshot, never hand-merge the JSON: regenerate it from the merged Rust source.

## Canonical generation pipeline

1. `v2-runtime.openapi.json` aggregates declared native `/api/v2/*` operations from the per-domain Rust contracts.
2. `same-path-runtime.openapi.json` describes native operations that intentionally retain v1 or unversioned method/path contracts.
3. `python-legacy.openapi.json` is a frozen compatibility-schema input for retained legacy DTOs. It is not a live Python handler.
4. `scripts/export_openapi_schema.mjs` merges those inputs into the committed snapshot `frontend/src/generated/openapi.json`, marking each native v2 operation `x-comicpile-native-v2` so the client can be rendered from the snapshot alone.
5. `scripts/generate_openapi_types.mjs` emits `frontend/src/generated/openapi.ts` and the thin `frontend/src/generated/nativeV2Client.ts` request-method client.

The generated client delegates to the existing `HttpClient`; it does not replace authentication refresh, CSRF, retry, or error handling.

```sh
pnpm run generate:api-contract  # needs cargo: Rust contracts -> committed openapi.json snapshot + types + client
pnpm run generate:api-types     # Node only: openapi.ts + nativeV2Client.ts from the committed snapshot
pnpm run check:api-contract     # needs cargo: fail unless the committed snapshot matches the Rust router
```

The `frontend` pnpm `predev`/`prebuild`/`prelint`/`pretypecheck`/`pretest` hooks run
`generate_api_artifacts.mjs --ensure`, which uses Node only and skips work when the snapshot
and generators are unchanged, so a clean checkout builds, typechecks and tests without Rust.

Do not hand-edit generated JSON or TypeScript, and commit only the snapshot. The Node generator tests and frontend typecheck run against freshly generated output in CI.

## Scope and routing

`v2-runtime.openapi.json` is the aggregate of declared native v2 operations, not a claim that every ingress route has a complete utoipa declaration. The operation catalogue is derived in memory by `scripts/route_inventory.mjs` from `docs/api/route-fragments/*.json` plus the residual `docs/api/route-catalogue-baseline.json`; `vercel.json` forwards every `/api` request to the native ingress via one static catch-all.

API version is a wire-contract version, not an implementation language. Retained v1 paths are served by native Rust where the router and generated same-path contract publish them. Unknown `/api/*` requests terminate at the Rust JSON 404 fallback in production.

## Domain and historical artifacts

- `issue-v2.openapi.json` is a domain contract artifact with its own Rust drift test; preferences is documented from its handlers (#6764). The bug-report v1 contract was deleted when #5956 retired its aliases.
- `roll-bootstrap-v1.openapi.json` is a frozen historical schema from the retired Python bootstrap operation. It is provenance, not a live oracle.
- The retired Python endpoint-oracle scripts/tests and SQL transcript are historical evidence only. Current verification uses Rust contract tests, Node route/generator tests, and DB-backed HTTP tests.

See `docs/API.md`, `docs/FRONTEND_OPENAPI_TYPES.md`, and `docs/RUST_FACTORY_ENDPOINT_PATTERN.md`.
