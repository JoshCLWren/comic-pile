# Frontend OpenAPI type boundary

Comic Pile generates frontend transport types from one committed OpenAPI snapshot plus a frozen legacy compatibility-schema input. The generated artifacts are transport authority, not a replacement for frontend-owned domain and view-model types.

## Generated artifacts

`frontend/src/generated/openapi.json` is the single committed generated snapshot (issue #6751). It is the merged client contract and carries the native operation membership in `x-comic-pile-native-operations`. The other generated files are gitignored build outputs:

- `native/contracts/v2-runtime.openapi.json` — aggregate declared native v2 operations.
- `native/contracts/same-path-runtime.openapi.json` — native operations retaining v1/unversioned paths.
- `frontend/src/generated/openapi.ts` and `frontend/src/generated/nativeV2Client.ts` — types and thin typed request methods derived from the snapshot.

`native/contracts/python-legacy.openapi.json` is a committed frozen compatibility DTO input, not a generated output; no Python runtime remains.

The shared service layer still owns authentication refresh, CSRF, retries, compatibility routes, and frontend-specific request composition. Do not replace `HttpClient` with a generated transport.

## Type ownership

Use generated types directly when the public shape is exact. Keep a handwritten type only when the frontend intentionally narrows, combines, or projects the wire shape, and derive it from generated schemas where possible so drift remains visible. `frontend/src/types.ts` and its compile-time Vitest contract tests are the current alias boundary; avoid copying stale lists of aliases into documentation.

## Regeneration

`pnpm run generate:api-contract` requires Rust and regenerates the contracts, the committed snapshot, and the TypeScript artifacts. `pnpm run generate:api-types` is Node-only and reads the committed snapshot. `openapi-typescript` is pinned in the root lockfile-managed dev dependencies (with a compatible TypeScript peer) instead of being fetched with `pnpm dlx`.

```sh
pnpm run generate:api-contract # Rust contracts + snapshot + types/client
pnpm run generate:api-types    # Node-only types/client from the snapshot
node scripts/check_openapi_snapshot.mjs # fail when the snapshot drifted
```

The `frontend` pnpm pre-hooks run `frontend/scripts/ensure-api-artifacts.mjs`, which is Node-only, skips generation when inputs are unchanged, and never invokes Cargo.

Never hand-edit the snapshot or generated TypeScript. On a snapshot merge conflict, regenerate from the merged Rust source with `pnpm run generate:api-contract` in the same PR; never hand-merge JSON. `scripts/check_openapi_snapshot.test.mjs`, `scripts/generate_openapi_types.test.mjs`, route-fragment tests, and frontend type checking provide the current gates.

`docs/api/v2-route-inventory.json` records runtime, consumers, and ingress destinations. When narrative guidance disagrees with the router, generated contract, or real caller, record and repair the discrepancy rather than inventing a route.
