# Frontend OpenAPI type boundary

Comic Pile generates frontend transport types from native Rust contracts plus a frozen legacy compatibility-schema input. The generated artifacts are transport authority, not a replacement for frontend-owned domain and view-model types.

## Generated artifacts

Only `frontend/src/generated/openapi.json` is committed (#6751); the rest are gitignored build outputs. Never hand-edit or hand-merge the snapshot: regenerate it from Rust with `pnpm run generate:api-contract`.

- `native/contracts/v2-runtime.openapi.json` — aggregate declared native v2 operations.
- `native/contracts/same-path-runtime.openapi.json` — native operations retaining v1/unversioned paths.
- `native/contracts/python-legacy.openapi.json` — frozen compatibility DTO input; no Python runtime remains.
- `frontend/src/generated/openapi.json` — the committed merged client schema snapshot; native v2 operations carry `x-comicpile-native-v2`.
- `frontend/src/generated/openapi.ts` — types rendered from the snapshot by the lockfile-pinned `openapi-typescript` in `tools/openapi-types`.
- `frontend/src/generated/nativeV2Client.ts` — thin typed request methods that delegate to the shared `HttpClient`.

The shared service layer still owns authentication refresh, CSRF, retries, compatibility routes, and frontend-specific request composition. Do not replace `HttpClient` with a generated transport.

## Type ownership

Use generated types directly when the public shape is exact. Keep a handwritten type only when the frontend intentionally narrows, combines, or projects the wire shape, and derive it from generated schemas where possible so drift remains visible. `frontend/src/types.ts` and its compile-time Vitest contract tests are the current alias boundary; avoid copying stale lists of aliases into documentation.

## Regeneration

After changing Rust DTOs or retained same-path operations, regenerate the snapshot and commit it in the same PR:

```sh
pnpm run generate:api-contract  # needs cargo: Rust contracts -> committed openapi.json snapshot + types + client
pnpm run generate:api-types     # Node only: openapi.ts + nativeV2Client.ts from the committed snapshot
pnpm run check:api-contract     # needs cargo: fail unless the committed snapshot matches the Rust router
```

The `frontend` pnpm `predev`/`prebuild`/`prelint`/`pretypecheck`/`pretest` hooks run
`generate_api_artifacts.mjs --ensure`, which uses Node only and skips work when the snapshot
and generators are unchanged, so a clean checkout builds, typechecks and tests without Rust.

Never edit generated JSON or TypeScript directly. `scripts/generate_api_artifacts.test.mjs`, `scripts/generate_openapi_types.test.mjs`, the CI drift guard, route-fragment tests, and frontend type checking provide the current gates.

`docs/api/route-fragments/*.json` plus `docs/api/route-catalogue-baseline.json` record runtime and consumers; `scripts/route_inventory.mjs` derives the catalogue, and every operation reaches Rust through the static `vercel.json` catch-all. When narrative guidance disagrees with the router, generated contract, or real caller, record and repair the discrepancy rather than inventing a route.
