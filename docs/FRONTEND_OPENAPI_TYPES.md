# Frontend OpenAPI type boundary

Comic Pile generates frontend transport types from the canonical OpenAPI snapshot exported by the native Rust router. The generated artifacts are transport authority, not a replacement for frontend-owned domain and view-model types.

## Generated artifacts

Only `frontend/src/generated/openapi.json` is committed (#6751/#6766); the rest are gitignored build outputs. Never hand-edit or hand-merge the snapshot: regenerate it from Rust with `pnpm run generate:api-contract`.

- `frontend/src/generated/openapi.json` — the committed canonical OpenAPI snapshot exported from the handler-coupled Rust router.
- `frontend/src/generated/openapi.ts` — types rendered from the snapshot by the lockfile-pinned `openapi-typescript` in `tools/openapi-types`.

The shared service layer still owns authentication refresh, CSRF, retries, and frontend-specific request composition. Frontend API calls use typed Axios (`typedOperation` / `HttpClient`) against the generated OpenAPI types; there is no generated SDK client.

## Migrating one operation (#6753)

Start with the Roll snooze shelf's `POST /api/v2/threads:batchGet`:

1. In `native/roll-service/src/thread_summaries.rs`, annotate the actual handler with
   `#[utoipa::path]` and derive schemas on its Serde types. A key that is always present
   but can carry null uses `#[schema(required)]` on the Option. Preserve the operation ID,
   security requirement and error envelope. Remove its documentation-only handler.
2. Register the handler in the domain's `contract_routes()` using
   `OpenApiRouter::new().routes(utoipa_axum::routes!(handler))`. Merge the router half
   (`.split_for_parts().0`) inside the family mount, not outside the existing state
   and middleware. Use that same function's `.into_openapi()` in the aggregate export.
   Keep the existing outer allowlist until the separate ingress migration. The route
   inventory recognizes this mount pattern; verify it with
   `node scripts/check_native_route_db_tests.mjs`.
3. Regenerate as below. In `frontend/src/services/api-threads.ts`, call
   `typedOperation(client, 'post', '/api/v2/threads:batchGet', {body: {thread_ids: threadIds}})`.
   Pass raw path values and separate query/header objects where required. The adapter
   handles encoding and delegates to the existing Axios client. Narrow rejected requests
   with Axios and `OperationError<method, path>`. Do not copy wire interfaces or pass a
   response generic. There is no generated SDK client; every caller uses
   `typedOperation` / `HttpClient` against the generated OpenAPI types.
4. Run `cargo test --locked -p comicpile-roll-service --lib thread_summaries` and, with
   `RUST_ROLL_TEST_DATABASE_URL` pointing to a disposable test database,
   `cargo test --locked -p comicpile-roll-service --test thread_summaries_batch_get_http`.
   Run `pnpm --dir frontend exec vitest run typedOperation api-threads resolveSnoozedSeriesCovers`
   and `pnpm --dir frontend exec tsc --noEmit -p tsconfig.test.json` for transport
   and negative compile assertions.

## Type ownership

Use generated types directly when the public shape is exact. Keep a handwritten type only when the frontend intentionally narrows, combines, or projects the wire shape, and derive it from generated schemas where possible so drift remains visible. `frontend/src/types.ts` and its compile-time Vitest contract tests are the current alias boundary; avoid copying stale lists of aliases into documentation.

## Regeneration

After changing Rust DTOs or route contracts, regenerate the snapshot and commit it in the same PR:

```sh
pnpm run generate:api-contract  # needs cargo: Rust router -> committed openapi.json snapshot + types
pnpm run generate:api-types     # Node only: openapi.ts from the committed snapshot
pnpm run check:api-contract     # needs cargo: fail unless the committed snapshot matches the Rust router
```

The `frontend` pnpm `predev`/`prebuild`/`prelint`/`pretypecheck`/`pretest` hooks run
`generate_api_artifacts.mjs --ensure`, which uses Node only and skips work when the snapshot
and generators are unchanged, so a clean checkout builds, typechecks and tests without Rust.

Never edit generated JSON or TypeScript directly. `scripts/generate_api_artifacts.test.mjs`, `scripts/generate_openapi_types.test.mjs`, the CI drift guard, route-fragment tests, and frontend type checking provide the current gates.

`docs/api/route-fragments/*.json` plus `docs/api/route-catalogue-baseline.json` record runtime and consumers; `scripts/route_inventory.mjs` derives the catalogue, and every operation reaches Rust through the static `vercel.json` catch-all. When narrative guidance disagrees with the router, generated contract, or real caller, record and repair the discrepancy rather than inventing a route.
