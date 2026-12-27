# Playwright Version Policy

This document is the source of truth for the Playwright version and browser revision
used across the Comic Pile workspace (issue #2390).

## Single intentional declaration

**`@playwright/test` is declared exactly once**: as a `devDependency` in
`frontend/package.json`. The root workspace `package.json` intentionally does **not**
declare Playwright.

All Playwright configs, specs, and invocations live in (or delegate to) the `frontend`
package:

- Configs: `frontend/playwright.config.ts`, `frontend/playwright.audit.config.ts`,
  `frontend/playwright.p0.config.ts`, `frontend/playwright.regression.config.ts`,
  and `frontend/playwright.prod-performance.config.ts`.
- Specs: `frontend/src/test/**/*.spec.ts` and `frontend/src/test/**/*.audit.ts`.
- Entry points: every `Makefile` target and CI job runs Playwright through
  `pnpm --filter frontend ...`, so `frontend/package.json` owns the version.

## Version source of truth

The canonical version is the `@playwright/test` version pinned in `pnpm-lock.yaml`
under the `frontend` importer. `playwright`, `playwright-core`, and `@playwright/test`
must all resolve to the same version (verified by lockfile consistency).

To change the Playwright version:

1. Edit `@playwright/test` in `frontend/package.json`.
2. Run `pnpm install` at the workspace root to update `pnpm-lock.yaml`.
3. Confirm `@playwright/test`, `playwright`, and `playwright-core` resolve to the same
   version in the lockfile.

## Browser revision source of truth

The Chromium browser revision is derived from the pinned `playwright-core` version by
Playwright's package-to-revision mapping. Any browser cache or container key for the
Chromium audit (#2388, #2389) must derive from that pinned Playwright version so a
version change automatically invalidates stale browser caches.

## Current Chromium audit and E2E entry points

These are the required Chromium paths that must continue to run:

- Rendered UI audit: `pnpm run audit:ui` (root) → `scripts/run_ui_audit.sh` →
  `pnpm --filter frontend exec playwright test --config=playwright.audit.config.ts`,
  followed by the inventory P0 regression scope against the same stack via
  `scripts/e2e-regression.mjs --scope p0` (the same selector the scheduled
  regression lane uses). The audit build sets `BUILD_DICE_PLAYGROUND=1` so
  inventory specs that navigate to the dice playground page can run; production
  builds never set it.
  CI: the nightly `rendered-audit` job in `.github/workflows/e2e-chromium-regression.yml`
  (via `.github/actions/ui-audit`) installs only the pinned Chromium binaries via
  `pnpm --filter frontend exec playwright install chromium`. It deliberately does
  **not** use `--with-deps`: that path runs `apt-get install` for fonts/xfonts from
  `security.ubuntu.com`, whose 503 responses broke the former PR job. The
  `ubuntu-24.04` runner already provides the browser system libraries, so no apt
  access is needed at runtime. The same rule applies to the
  `chromium-regression` job in that workflow.
- Full E2E suite: `make verify-e2e` → `pnpm --filter frontend run test:e2e` (use focused Playwright specs locally; full suites run in CI unless explicitly requested).
- P0 Chromium suite: `pnpm --filter frontend run test:e2e:p0`
  (`playwright.p0.config.ts`).
- Quick/dev E2E: `pnpm --filter frontend run test:e2e:quick`.
- Production performance: `pnpm --filter frontend exec playwright test --config=playwright.prod-performance.config.ts`.
  The package's `test:e2e:prod-smoke`, `test:e2e:prod-profile`, and `test:e2e:prod-all`
  scripts reference configs that are not currently tracked; do not present them as
  runnable until those configs are restored.

Firefox and WebKit are optional diagnostics only and are not required release coverage.
