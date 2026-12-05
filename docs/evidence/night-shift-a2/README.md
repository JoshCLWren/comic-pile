# Night Shift A2 browser evidence (#6043)

<!-- docs-path-check: historical -->

Issue-scoped rendered evidence for the A2 quiet-chrome change. It follows the
[`night-shift-a1`](../night-shift-a1/README.md) layout: `before/` is the merged
state this continuation started from (`main` at `b401d843a`, which already
contains the A1 palette and the `#6135` quiet-action foundation) and `after/` is
this change. A2 does not alter the approved palette; it changes the treatment of
shared surfaces and actions.

The A1→A2 Shuffle danger tint, Roll halo and page-heading glow were removed in
`#6135`, so they are already absent from the captured `before/` baseline and are
not deltas of this continuation. This continuation adds shared focus rings,
replaces local filled/hover secondary-action dialects with `.action-quiet`, and
removes the rating-readout glow.

## File layout

- `before/` / `after/` — public first-paint and public route captures at every
  supported viewport, plus `computed-colors.json`.
- `before/authenticated/` / `after/authenticated/` — Roll, Queue, History and
  Reading Lists at all five viewports, expanded/collapsed sidebar variants,
  the Shuffle Queue confirmation, Creators, Identity Inbox, Glossary, public
  login, and a forced Queue load failure.
- `before/computed-styles.json` / `after/computed-styles.json` — the computed
  measurements produced by the authenticated Chromium spec.
- `after/shared-primitives/` — the named shared-surface captures (destructive
  dialog, mobile More tray) and their computed measurements.

## What was captured

- **Public/first paint:** bootstrap shell, landing, login and forgot-password at
  `1440×900`, `1024×768`, tablet `820×1180`, `390×844` and `320×568`, with
  `computed-colors.json` per label. The bootstrap capture aborts page JavaScript
  so it measures the inline first-paint shell, not a hydrated React state.
- **Authenticated shell:** Roll, Queue, History and Reading Lists at all five
  viewports, from synthetic fixture users in a disposable local PostgreSQL
  database. `before/` and `after/` also include expanded/collapsed sidebar
  variants and the Shuffle Queue confirmation at `1440×900`.
- **Shared primitives:** the Delete Series dialog with its Cancel action at rest
  and on hover, the Modal close control with a keyboard focus ring, and the
  mobile More tray rows at `390×844`.
- **Additional after-only surfaces:** Creators, Identity Inbox and Glossary
  (support) at `1440×900` and `390×844`, public login, a forced Queue load
  failure, and the shared sidebar/login states. These are after-only because
  the baseline capture did not include them; the palette is unchanged there.

The `/rate` route redirects to Roll, so the Roll captures cover its rendered
destination. Search is the Queue search control, captured with the Queue
header. There is no standalone settings route; the sidebar and mobile More
tray are the remaining user chrome.

## Measured computed values

| Measurement | Before (`b401d843a`) | After (this change) |
| --- | --- | --- |
| Page / bootstrap shell | `rgb(20, 23, 29)` | `rgb(20, 23, 29)` (unchanged) |
| Navigation surface | `rgb(27, 31, 39)` | `rgb(27, 31, 39)` (unchanged) |
| Panel / dialog surface | `rgb(34, 40, 50)` | `rgb(34, 40, 50)` (unchanged) |
| Queue Shuffle fill | `rgba(0, 0, 0, 0)` transparent (`#6135`) | unchanged |
| Queue Shuffle text / border | `rgb(178, 189, 203)` / `rgb(54, 62, 76)` (`#6135`) | unchanged |
| Queue Shuffle text contrast on page | **9.43:1** | **9.43:1** |
| Shuffle confirmation fill | transparent, comic-emphasised text `rgb(156, 219, 233)` (`#6135`) | unchanged |
| Shuffle confirmation text contrast on dialog | **9.68:1** | **9.68:1** |
| Destructive dialog Cancel at rest | panel hover token / local dialect | transparent `.action-quiet` |
| Destructive dialog Cancel hover | — | `rgb(43, 51, 64)` (`--theme-bg-hover`) |
| Modal close keyboard focus ring | no visible ring | `rgb(156, 219, 233)` 2px (`--theme-focus-ring`) |
| Mobile More tray row rest / hover | transparent, `rgb(43, 51, 64)` on hover (`#6135`) | unchanged |
| Rating readout text shadow | 30px accent glow (`styles.css` source) | `none` |
| Roll halo behind die | none (`halo: false`, removed in `#6135`) | none |
| Page heading text shadow | none (removed in `#6135`) | none |

The full rendered measurement set is in
`after/computed-styles.json` and `after/shared-primitives/computed-styles.json`;
the exact first-paint/shell token reads are in `before/computed-colors.json` and
`after/computed-colors.json`. Status roles, focus rings, icon targets and all
action labels/behaviour are unchanged.

## Reproduce

Public captures from the repository root:

```sh
pnpm run build
python3 -m http.server 4182 --directory static/react
# Serve a pre-A2 build on 4183 for the before label.
cd frontend
EVIDENCE_BASE_URL=http://127.0.0.1:4182 node scripts/capture-night-shift-a2-evidence.mjs after
EVIDENCE_BASE_URL=http://127.0.0.1:4183 node scripts/capture-night-shift-a2-evidence.mjs before
```

Authenticated captures use a disposable local database (never the owner's
reading history) and the focused Chromium specs:

```sh
make dev   # native API on :8010, Vite on :5173
cd frontend
BASE_URL=http://localhost:5173 pnpm exec playwright test \
  src/test/night-shift-quiet-chrome.spec.ts \
  src/test/night-shift-quiet-shared-primitives.spec.ts \
  --project=chromium --workers=1
```

Screenshots are written to `frontend/test-results/night-shift-a2/screenshots/`
and `frontend/test-results/night-shift-a2-shared-primitives/screenshots/`; the
checked-in copies live under `before/authenticated/` and
`after/authenticated/`, `after/shared-primitives/`. Source-string guards live in
`frontend/src/unit/nightShiftQuietChrome.test.tsx`,
`frontend/src/unit/nightShiftQuietSharedPrimitives.test.tsx` and
`frontend/src/unit/nightShiftPalette.test.ts`.

## Unverified states

Deployment and authenticated production verification are outside this child;
the parent #6040 retains that acceptance. Identity Inbox fixture content was
empty, so only its shell was verified; its item-level quiet actions are covered
by the unit contract, not a screenshot. The rating-readout glow removal is
verified as a computed CSS rule and a source guard; no Roll rating-view
screenshot was captured, so rendered rating-view contrast is not claimed. No
owner reading, rating or queue data was touched.
