# Chromium regression discovery (scheduled + dispatch)

Issue: [#1483](https://github.com/JoshCLWren/comic-pile/issues/1483) (epic [#1476](https://github.com/JoshCLWren/comic-pile/issues/1476))

This is the inventory-driven Chromium regression lane. It runs daily and by explicit manual dispatch. The scheduled workflow is not a required pull-request gate. P0 is the high-trust core scope and must stay green when selected; `playwright.p0.config.ts` remains available for focused P0 reproduction.

## Coverage source of truth

`docs/e2e-behavior-inventory/` maps covered behavior IDs to Playwright specs under `frontend/src/test/`, with one `<area>.yaml` fragment per behavior area and the field contract in `_meta.yaml` (#6892). Add a behavior to its area's fragment; a scenario ID used twice in any fragments, or an entry filed under another area, fails selection. `scripts/e2e_regression_select.py` resolves a scope and fails closed when a covered behavior names a missing spec.

| Scope | Priorities | Use |
| --- | --- | --- |
| `p0` | P0 | Core-journey verification |
| `p1-p2` | P1, P2 | Default scheduled discovery |
| `all` | P0, P1, P2 | Complete inventory sweep |

The selector reports unmapped specs and skipped behaviors so inventory drift stays visible. Never edit statuses speculatively or delete a spec to get green.

## Optional cold phone Queue sample

On a manual **E2E Chromium Regression** dispatch, select **cold_phone_queue**. After the selected inventory suite succeeds, one additional Chromium context opens `/queue` at 390 × 844 with mobile and touch emulation. The disposable CI account has one seeded issue; setup uses the API before the timed browser navigation.

The separate `cold-phone-queue-<run_id>-<attempt>` artifact contains `sample.json`: time from navigation start to the document's first byte, DOMContentLoaded, and the runner's first successful observation of the seeded card. The last value is an upper bound, not a paint timestamp. “Cold” means a fresh browser context, not a cold backend. This is a single reduced-motion loopback observation without CPU or network throttling, not a physical-phone or production benchmark. Scheduled runs and normal desktop audits do not collect it.

## UI video evidence dispatch (owner rule 2026-12-20)

Every UI pull request attaches Playwright video of a passing run at 390px and 1440px. This lane is the only one that can retain video for passing tests: `playwright.regression.config.ts` defaults to `video: 'retain-on-failure'`, and the `video_mode` dispatch input threads to `PLAYWRIGHT_VIDEO_MODE`. Only the literal `always` overrides the default, so scheduled runs and ordinary dispatches are unchanged.

Dispatch against the pull request branch (the ref must contain the workflow file):

```bash
gh workflow run e2e-chromium-regression.yml \
  --repo JoshCLWren/comic-pile \
  --ref <pr-branch> \
  -f scope=p1-p2 \
  -f video_mode=always
```

The `scope` input is unchanged: it still selects `p0`, `p1-p2` (default) or `all` from the inventory, so pick the scope that contains the specs owning the changed behavior. The evidence appears as `ui-video-evidence-<run_id>-<attempt>` (`.webm` files under `frontend/test-results/regression/artifacts/`), with the lane's 14-day retention. `if-no-files-found: error` makes a dispatch that recorded no video fail instead of passing silently. The `regression-results` and `regression-report` artifacts still carry the same files plus JSON, traces and logs.

### 390px and 1440px coverage

The widths are chosen inside the specs, not by the workflow, so the selected spec must contain both:

| Spec / matrix | 1440 | 390 |
| --- | --- | --- |
| `rollStageFixtures.ts` `VIEWPORTS` (used by `issue-6045-roll-stage-geometry.spec.ts`) | yes (`desktop-1440x900`) | yes (`mobile-390x844`) |
| `issue-6941-roll-toolbar-assembly.spec.ts` own matrix | no (widest is 1024/1760) | yes (`phone-390x844`) |
| `rollTransitionFixtures.ts` `VIEWPORTS` (used by `issue-6638-rate-cover-handoff.spec.ts`, `issue-7301-save-return-position.spec.ts`) | yes | yes (both specs also run 320) |
| `roll-layout-containment.spec.ts` own matrix | yes | no (narrow widths are 320/375; extend that spec's matrix for a 390 capture) |
| P0 scope: `p0-mobile-interaction.spec.ts` | no | yes (390x844); the P0 roll-selection spec uses the default desktop viewport |

### Latency on roll/offer

Existing fixture hooks hold a cover decode (`originalDelayMs`, `originalGate`) and a rate write (`rateDelayMs`) in `rollTransitionFixtures.ts`; `issue-6638-rate-cover-handoff.spec.ts` uses 5000 ms and 400 ms examples. There is no 2-3 s offer-latency helper: `rollStageFixtures.ts` fulfills `/roll/offer` immediately. The video therefore shows the product's real offer timing. A slow-offer capture needs a delay option added to the owning spec's fixture (a spec change), not a workflow input; this runbook does not claim one exists.

## Local runtime contract

The application runtime is native Rust. Python is used only for repository tooling and the same-origin static/API ingress script; there is no FastAPI backend.

1. Claim a port slot under the local-factory worktree/port policy.
2. Create the Python tooling environment required by the selector (`uv venv && uv sync --all-extras`).
3. Start a disposable PostgreSQL database and apply every migration with `comicpile-migrate`.
4. Build the frontend.
5. Start the native service with `TEST_ENVIRONMENT=true`, a slot-specific loopback bind, and `RUST_ROLL_DATABASE_URL`/`RUST_ROLL_JWT_SECRET`.
6. Start `scripts/e2e_native_ingress.py` on the slot's browser origin. It proxies every `/api/*` request to native Rust and serves `static/react` for other paths.
7. Point `BASE_URL` at that ingress. Check native `/api/v2/health` directly and require an unauthenticated `/api/v2/threads` request through the ingress to return 401; ingress `/health` alone proves only static serving.

Pin only `RUST_ROLL_DATABASE_URL` to the disposable database using a plain `postgresql://` URL. Invoke the migration runner with `MIGRATE_DATABASE_URL="$RUST_ROLL_DATABASE_URL"`; do not maintain independent `DATABASE_URL` or `TEST_DATABASE_URL` pins for this lane. The exact slot-safe commands are in `.agents/skills/e2e-chromium-regression/SKILL.md`. Never point a test run at production or a shared reader database, and never pass Redis configuration; Redis is unused.

## Run a scope

From `frontend/` after the runtime is ready:

```bash
E2E_SELECTOR_PYTHON="$PWD/../.venv/bin/python" \
  node scripts/e2e-regression.mjs --scope p0 --list
E2E_SELECTOR_PYTHON="$PWD/../.venv/bin/python" \
  node scripts/e2e-regression.mjs --scope p0 --skip-build
E2E_SELECTOR_PYTHON="$PWD/../.venv/bin/python" \
  node scripts/e2e-regression.mjs --scope p1-p2 --skip-build
```

`make verify-e2e-regression SCOPE=...` is the root wrapper. Build first unless reusing a current per-worktree `static/react` build.

## CI workflow

Playwright does not run on pull requests or on push to `main`. The rendered
screen audit and P0 scope run only in the `rendered-audit` job in
`.github/workflows/e2e-chromium-regression.yml` (nightly schedule or manual
dispatch), which uses `.github/actions/ui-audit` to run `pnpm run audit:ui`
and then `scripts/e2e-regression.mjs --scope p0` against the same audit stack
(see `scripts/run_ui_audit.sh`). The selection artifact is the same
`test-results/regression/selection.json` the `chromium-regression` job
produces, so the rendered-audit and regression P0 selections cannot diverge.
The P1/P2 scope stays scheduled/dispatch-only in the `chromium-regression`
job and is not a PR gate. Playground-dependent specs are excluded from the
default `frontend/playwright.config.ts` (they need the `BUILD_DICE_PLAYGROUND=1`
build that only the audit and regression lanes produce); run them through this
lane.

`.github/workflows/e2e-chromium-regression.yml`:

- runs daily at 04:47 UTC and accepts manual `scope`/worker/`video_mode` inputs;
- provisions one disposable PostgreSQL database;
- builds the frontend and native Rust service, applies refinery migrations, and starts native Rust plus `scripts/e2e_native_ingress.py` on `:9000`;
- pins `TEST_ENVIRONMENT=true` so native auth throttling uses the browser-test contract;
- selects specs from the canonical inventory and runs Chromium only; and
- uploads results, selection, traces/screenshots/video, and native/ingress logs for every run, including failures.

The workflow has `contents: read` only and never creates issues or applies issue/PR labels.

## Failure policy

P0 failures are owned repair work: reproduce with focused evidence and fix the product or test before pushing. P1/P2 failures are discovery signals. Preserve `frontend/test-results/regression/results.json`, `selection.json`, traces, screenshots, video, and native/ingress logs.

Reconcile failures against existing issues/PRs and group by root cause. The Rust-cutover backlog freeze prohibits creating a new issue or sub-issue without explicit owner authorization. Attach evidence to the existing canonical issue/PR and request a scope decision when new work is genuinely required. Never create one ticket per failed test.

Firefox and WebKit are optional diagnostics, not required release coverage.

## Maintaining the lane

- Inventory edits: run `tests/test_e2e_regression_select.py` and `--list` for every affected scope.
- Selector/config/workflow edits: validate the workflow YAML and the results walker against a real `results.json` (`suites[].specs[].tests[]`).
- After lane changes, run `--list` for every scope plus one real P0 run end to end.
- Use `/api/v2/dependencies/` for current dependency writes. Retained v1 thread-dependency reads are native compatibility operations, not a Python runtime.
