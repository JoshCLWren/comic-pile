# Night Shift A2 browser evidence (#6043)

<!-- docs-path-check: historical -->

Issue-scoped rendered evidence for the A2 quiet-chrome change. It follows the
[`night-shift-a1`](../night-shift-a1/README.md) layout: `before/` is the merged
A1 foundation (`58d053f7c`) and `after/` is this change. A2 does not alter the
approved palette; it changes the treatment of shared surfaces and actions.

## What was captured

- **Public/first paint:** bootstrap shell and login page at `1440×900`,
  `1024×768`, tablet `820×1180`, `390×844` and `320×568`, with
  `computed-colors.json` per label. The bootstrap capture aborts page JavaScript
  so it measures the inline first-paint shell, not a hydrated React state.
- **Authenticated shell:** Roll, Queue, History and Reading Lists at all five
  viewports, from synthetic fixture users in a disposable local PostgreSQL
  database. `before/` and `after/` also include expanded/collapsed sidebar
  variants and the Shuffle Queue confirmation at `1440×900`.
- **Additional after-only surfaces:** Creators, Identity Inbox and Glossary
  (support) at `1440×900` and `390×844`, public login, a forced Queue load
  failure, and the shared sidebar/login states. These are after-only because
  the A1 baseline agent did not capture them; the palette is unchanged there.

The `/rate` route redirects to Roll, so the Roll captures cover its rendered
destination. Search is the Queue search control, captured with the Queue
header. There is no standalone settings route; the sidebar and mobile More
tray are the remaining user chrome.

## Measured computed values

| Measurement | Before (A1) | After (A2) |
| --- | --- | --- |
| Page / bootstrap shell | `rgb(20, 23, 29)` | `rgb(20, 23, 29)` (unchanged) |
| Navigation surface | `rgb(27, 31, 39)` | `rgb(27, 31, 39)` (unchanged) |
| Panel / dialog surface | `rgb(34, 40, 50)` | `rgb(34, 40, 50)` (unchanged) |
| Queue Shuffle fill | `rgba(178, 153, 153, 0.1)` danger tint | `rgba(0, 0, 0, 0)` transparent |
| Queue Shuffle text / border | danger `rgb(241, 153, 153)` / danger tint | `rgb(178, 189, 203)` / `rgb(54, 62, 76)` |
| Queue Shuffle text contrast on page | — | **9.43:1** |
| Shuffle confirmation fill | solid `rgb(241, 153, 153)` danger | transparent, comic-emphasised text `rgb(156, 219, 233)` |
| Shuffle confirmation text contrast on dialog | — | **9.68:1** |
| Roll halo behind die | 288–320px radial element with `blur(100px)`/`blur(120px)` | none (`halo: false`) |
| Page heading text shadow | 20px accent glow | `none` |

The full rendered measurement set is in
`after/computed-styles.json`; the exact first-paint/shell token reads are in
`before/computed-colors.json` and `after/computed-colors.json`. Status roles,
focus rings, icon targets and all action labels/behaviour are unchanged.

## Reproduce

Public captures from the repository root:

```sh
pnpm run build
python3 -m http.server 4182 --directory static/react
# Serve an origin/main build on 4183 for the before label.
cd frontend
node scripts/capture-night-shift-a2-evidence.mjs before
node scripts/capture-night-shift-a2-evidence.mjs after
```

Authenticated captures use a disposable local database (never the owner's
reading history) and the focused Chromium spec:

```sh
make dev   # native API on :8010, Vite on :5173
cd frontend
BASE_URL=http://localhost:5173 pnpm exec playwright test \
  src/test/night-shift-quiet-chrome.spec.ts --project=chromium --workers=1
```

Screenshots are written to `frontend/test-results/night-shift-a2/screenshots/`.
Source-string guards live in `frontend/src/unit/nightShiftQuietChrome.test.tsx`
and `frontend/src/unit/nightShiftPalette.test.ts`.

## Follow-up quiet-chrome pass

The shared `.action-quiet` treatment also covers the supporting controls the
first pass left filled: History recovery/reset, creator view-mode selection
(restrained `--theme-bg-hover` + comic-accent text/border instead of solid
primary), the landing demo link, settings sign-out, identity-inbox pagination
and item actions, CBL/planner/dependency utilities, and dialog/error recovery
actions across Queue, Roll, Reading Lists and position editing. The rating-value
ambient glow was also removed. No palette token, surface color, status role,
accessible label or callback changed. The treatment is guarded by
`frontend/src/unit/nightShiftQuietChromeSurfaces.test.tsx` and the rendered
assertions added to `frontend/src/test/night-shift-quiet-chrome.spec.ts`.

## Unverified states

Deployment and authenticated production verification are outside this child;
the parent #6040 retains that acceptance. Identity Inbox fixture content was
empty, so only its shell was verified. The follow-up Chromium assertions run in
the CI browser lane; the implementation environment for that pass had no
browser, so no additional screenshots were produced there. No owner reading,
rating or queue data was touched.
