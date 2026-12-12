# Issue #6751 baseline evidence

Measured on the worker checkout before the first edit, starting from `main` at
`f7f7f934210c8eac8fa269015ced58854ea6eec5`.

## Representative response-field change

Traced through the generation pipeline (the issue allows a trace instead of
shipping a fake field):

- Authored: one Rust DTO/handler file, plus its focused Rust test when behavior
  changes (1-2 files).
- Generated before: `native/contracts/v2-runtime.openapi.json`,
  `native/contracts/same-path-runtime.openapi.json` when the operation is
  same-path, `frontend/src/generated/openapi.json`,
  `frontend/src/generated/openapi.ts` and
  `frontend/src/generated/nativeV2Client.ts` (up to 5 files, all untracked).
- Generated after: the same 5 files are still produced locally, but only
  `frontend/src/generated/openapi.json` is committed (1 file). The contracts,
  `frontend/src/generated/openapi.ts` and
  `frontend/src/generated/nativeV2Client.ts` stay untracked build outputs.

The committed snapshot contains 220 paths and preserves all 208 native v2
client operations through `x-comic-pile-native-operations`.

## Clean Node-only checkout

Removed every untracked generated API file and ran the frontend ensure hook
with `~/.cargo/bin` removed from `PATH` (`cargo` and `rustc` both absent):

- First run: generated `frontend/src/generated/openapi.ts` and
  `frontend/src/generated/nativeV2Client.ts` in about 1.0s.
- Second run: cached, no regeneration.
- `frontend/scripts/ensure-api-artifacts.mjs --check`: passed.
- Frontend lint, typecheck and build: passed without invoking Cargo.

## Timing

- Warm `pnpm run generate:api-contract` (Cargo artifacts already compiled):
  2.8s.
- `pnpm run generate:api-types`: about 0.4-0.6s.
- Cold Rust contract compile: several minutes in this environment; it was not
  instrumented precisely and CI timings are not available from this worker.

## Limitations

CI timing and the actual production deployment cannot be measured from this
worker. The PR adds an enforced Node-only CI job and a Rust-only focused test
job; exact-head CI and deployment verification belong to the trusted wrapper.
