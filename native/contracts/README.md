# Native OpenAPI contracts

The canonical OpenAPI contract is generated from the handler-coupled Rust router (`comicpile-roll-service`, `v2_openapi` example). No Python application or runtime OpenAPI endpoint exists.

**One generated file is committed: the snapshot `frontend/src/generated/openapi.json`** (#6751/#6766). `frontend/src/generated/openapi.ts` stays a gitignored build output rendered from that snapshot. A Rust route or DTO change regenerates the snapshot with `pnpm run generate:api-contract` in the same PR. CI regenerates it from Rust and fails unless the committed file matches; frontend jobs render the types from the snapshot with Node only. On a merge conflict in the snapshot, never hand-merge the JSON: regenerate it from the merged Rust source.

## Canonical generation pipeline

1. The Rust `v2_openapi` example exports the canonical OpenAPI document from the router.
2. `scripts/generate_api_artifacts.mjs --contract` writes that document to the committed snapshot `frontend/src/generated/openapi.json` and renders `frontend/src/generated/openapi.ts`.
3. `scripts/generate_openapi_types.mjs` emits `frontend/src/generated/openapi.ts` from the committed snapshot (Node only, lockfile-pinned `openapi-typescript`).

There is no custom SDK generator and no handwritten duplicate transport DTO layer; frontend API calls use typed Axios against the generated OpenAPI types.

```sh
pnpm run generate:api-contract  # needs cargo: Rust router -> committed openapi.json snapshot + types
pnpm run generate:api-types     # Node only: openapi.ts from the committed snapshot
pnpm run check:api-contract     # needs cargo: fail unless the committed snapshot matches the Rust router
```

The `frontend` pnpm `predev`/`prebuild`/`prelint`/`pretypecheck`/`pretest` hooks run
`generate_api_artifacts.mjs --ensure`, which uses Node only and skips work when the snapshot
and generator are unchanged, so a clean checkout builds, typechecks and tests without Rust.

Do not hand-edit generated JSON or TypeScript, and commit only the snapshot.

## Scope and routing

The committed snapshot is the aggregate canonical contract for operations served by the native Rust router. The operation catalogue is derived in memory by `scripts/route_inventory.mjs` from `docs/api/route-fragments/*.json` plus the residual `docs/api/route-catalogue-baseline.json`; `vercel.json` forwards every `/api` request to the native ingress via one static catch-all.

API version is a wire-contract version, not an implementation language. Unknown `/api/*` requests terminate at the Rust JSON 404 fallback in production.

See `docs/API.md` and `docs/FRONTEND_OPENAPI_TYPES.md`.
