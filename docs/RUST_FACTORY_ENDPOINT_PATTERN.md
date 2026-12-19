# Rust API endpoint implementation pattern

Use this as an implementation checklist, not an alternative API architecture. The authoritative product contract is #4335 and its latest owner decisions. Preserve the exact resource contract and migrate the real caller; do not create a parallel unused endpoint, temporary feature flag, or Python fallback.

## Implementation checklist

1. Start from the owning resource module and its family file in `native/roll-service/src/routes/`. Preserve `AuthenticatedUser`, `AppState`, `ApiError`, the bounded DB pool, owner-scoped SQL, and transaction boundaries.
2. Define request/response DTOs with `serde`/`utoipa`. Validate bounds, nullability, errors, and ownership before database work.
3. Register the exact HTTP method/path once, in the family file's `mount` in `native/roll-service/src/routes/`. That is the single application route registry (#6754): the Vercel entrypoint `api/native_api.rs` delegates `/api/*` directly to it, so no second ingress registration exists or is needed. (The only exceptions registered in `api/native_api.rs` are the database-free health/metrics/demo handlers.)
4. Catalogue the operation in `docs/api/route-fragments/*.json` (or the residual `docs/api/route-catalogue-baseline.json` if its family has no fragment yet). No `vercel.json` edit is needed for a new route: one static catch-all forwards every `/api` request to Rust. Edit `vercel.json` only for reviewed static-routing changes, in the same PR.
5. Switch the real caller under `frontend/src/services/`, regenerate contracts/types, and add focused frontend tests. Do not infer implementation language from an API version.
6. For writes, use owner-scoped SQL in a transaction, serialize concurrent writers where required, preserve idempotency/locking, and assert the resulting rows. Add a disposable-PostgreSQL HTTP test for the route.
7. Verify route precedence and wrong-method behavior with method/path lookups rather than fixed route indexes. Keep unrelated routes intact when reconciling branch drift.
8. After CI on the current commit and independent review, verify a successful authenticated production request uses the Rust entrypoint and achieves the requested behavior.

## Focused checks

```bash
cargo test --locked -p comicpile-roll-service <module-or-filter>
node scripts/check_static_vercel_routing.mjs
node scripts/generate_live_route_census.mjs --check
node --test scripts/check_static_vercel_routing.test.mjs
pnpm run generate:api-contract            # regenerate and commit frontend/src/generated/openapi.json
node scripts/check_native_route_db_tests.mjs
```

CI validates the static ingress contract and current Rust/Node contract tests. Nothing in this checklist regenerates tracked routing files. DB-backed tests require `RUST_ROLL_TEST_DATABASE_URL` and must use disposable PostgreSQL, never production.

The retired Python endpoint-oracle scripts/tests are historical and must not be used as current gates. The current witnesses are Rust DB-backed HTTP tests, Node route tests, frontend type checks, and CI on the current commit.

## Quality measurement

The read-only first-head scorecard runs from `.github/workflows/rust-first-head-quality.yml`. Its retained artifacts distinguish passed, failed, cancelled, incomplete, and missing first-head runs; they do not authorize merging or classify root cause without investigation.

```bash
python scripts/report_rust_first_head_ci.py --since 2026-10-29 --format markdown
```
