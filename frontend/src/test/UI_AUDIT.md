# Cross-page UI visual and geometry audit

Issue #2043 adds a diagnostic Playwright harness for inspecting rendered Comic Pile UI states across representative viewport classes. It collects evidence. It does not define a visual redesign contract and its warnings are not test failures.

## Run it

From the repository root:

```bash
pnpm run audit:ui
```

This is the self-contained acceptance command. It:

1. starts an isolated Docker Compose audit stack (PostgreSQL, an unused Redis compatibility service, the native Rust migration/service, and nginx; no Python application runtime);
2. waits for the API at the canonical local E2E/audit address `http://127.0.0.1:8002`;
3. builds the frontend with `BUILD_DICE_PLAYGROUND=1` (a test-only flag;
   production builds never set it, so the devtools playground page never ships);
4. runs the rendered audit in Chromium with one worker;
5. runs the inventory P0 regression scope against the same stack via
   `scripts/e2e-regression.mjs --scope p0` — the same selector the scheduled
   regression lane uses — writing its selection artifact to
   `frontend/test-results/regression/selection.json`;
6. tears the isolated stack down on success or failure.

Step 5 requires a Python with PyYAML for the inventory selector. The script
uses `E2E_SELECTOR_PYTHON` when set, then `<repo>/.venv/bin/python` when it
exists (e.g. after `uv sync --locked`), and falls back to `python3`.

Generated browser/audit evidence remains on the host after stack cleanup under:

- `frontend/test-results/ui-audit/report.md`
- `frontend/test-results/ui-audit/report.json`
- `frontend/test-results/ui-audit/screenshots/`
- `frontend/test-results/regression/` (`selection.json`, `results.json`, `artifacts/`) — P0 inventory selection and results from step 5

`frontend/test-results/` is already ignored by the repository, so generated audit evidence stays local unless a specific artifact is deliberately promoted later. The output directory is cleared at the beginning of each audit run so stale screenshots cannot masquerade as current evidence.

The wrapper uses a unique Compose project name by default and the test Compose file does not use global fixed container names. If port 8002 is deliberately occupied by another E2E stack, `AUDIT_API_PORT` may override the host port; the wrapper passes the matching `BASE_URL` to Playwright.

### Low-level runner

If an appropriate test backend is already running, the frontend package still exposes the lower-level command:

```bash
cd frontend
BASE_URL=http://127.0.0.1:8002 pnpm run audit:ui
```

That command does **not** own backend startup or cleanup. Use the repository-root command for normal local acceptance and CI-equivalent execution.

## Covered states

Each viewport gets a fresh `authenticatedWithThreadsPage` fixture, which creates an isolated authenticated user with three deterministic ten-issue threads. The Roll rating scenario saves the same rating inside that viewport's isolated fixture before History is captured, so viewport comparisons begin from equivalent state instead of sharing mutations from earlier viewport passes. The audit does not depend on production reading data.

It captures:

- Roll
- Roll rating state, entered deterministically by rolling the die
- Queue
- History, after the fixture has saved a rating
- Crossovers
- Continuity Plans index
- Continuity Planner at `/continuity-plans/new`
- the Roll manual-picker dialog

Each state is exercised at 390x844, 820x1180, 1280x900, and 1920x1080.

## Screenshot stability

The audit controls user-visible volatility so repeated captures are useful as future regression evidence:

- the browser clock is fixed for audit pages
- Chromium uses the `en-US` locale and UTC timezone
- the generated fixture username is rewritten only in browser responses to a fixed display value
- History session timestamps are rewritten only in browser responses to fixed display values
- CSS animation/transition timing is disabled and fonts are awaited before capture
- the WebGL dice canvas is masked because GPU rendering is not a stable cross-machine pixel source; its surrounding rendered geometry is still audited

The server-side fixture identity and persisted records are not rewritten by this stabilization layer.

## What is measured

Geometry checks use the rendered page rather than Tailwind class names. Evidence includes `getBoundingClientRect()`, viewport dimensions, document and element scroll dimensions, computed positioning and overflow styles, visibility, and rectangle intersections.

The report can warn about:

- document-level horizontal overflow
- fixed or sticky chrome intersecting meaningful content
- interactive elements escaping nearby semantic containers
- controls clipped by non-scrollable ancestors
- fixed/sticky controls rendered outside their reachable viewport, or controls outside reachable document width
- dialogs exceeding the usable viewport without an internal vertical scroll path
- substantial collisions between independent interactive controls
- large vertical blank regions in stable states where that check is meaningful

Warnings include the state, route, viewport, element descriptions, concrete measurements, and confidence needed to reproduce and triage the observation. They are intentionally diagnostic. A warning does not make the audit command fail. Fixture setup, navigation, browser-health, high-confidence invariant, screenshot, or report-generation failures still fail the harness and therefore CI.

## Computed-style inventory

For visible semantic page elements, panels, and controls, the JSON and Markdown reports inventory useful computed-style signals such as radii, typography, colors, shadows, spacing, dimensions, border treatments, button/control treatments, and card/panel treatments. Counts and representative elements are included for context.

The inventory is descriptive evidence, not a list of defects. A unique value is not automatically a problem.
