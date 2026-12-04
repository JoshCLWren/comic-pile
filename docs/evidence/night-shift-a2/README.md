# Night Shift A2 browser evidence (#6043)

<!-- docs-path-check: historical -->

Issue-scoped rendered evidence for the A2 quiet-chrome change. The first-pass
computed captures follow the [`night-shift-a1`](../night-shift-a1/README.md)
layout: `before/` is the merged A1 foundation (`58d053f7c`) and `after/` is the
A2 change. A2 does not alter the approved palette; it changes the treatment of
shared surfaces and actions. The follow-up before/after screenshots below use
the pull request base (`a6cf3d1de`, already carrying the first A2 pass) as their
`before` baseline so every changed follow-up surface has a directly comparable
pair.

## What was captured

- **Public/first paint:** bootstrap shell and login page at `1440×900`,
  `1024×768`, tablet `820×1180`, `390×844` and `320×568`, with
  `computed-colors.json` per label. The bootstrap capture aborts page JavaScript
  so it measures the inline first-paint shell, not a hydrated React state.
- **Authenticated shell:** Roll, Queue, History and Reading Lists at all five
  viewports, from synthetic fixture users in a disposable local PostgreSQL
  database. The spec also captures expanded/collapsed sidebar variants and the
  Shuffle Queue confirmation; the follow-up pass below retains those states as
  tracked before/after artifacts.
- **Additional after-only surfaces:** Creators, Identity Inbox and Glossary
  (support) at `1440×900` and `390×844`, public login, a forced Queue load
  failure, and the shared sidebar/login states. These are after-only because
  the A1 baseline agent did not capture them; the palette is unchanged there.

The `/rate` route redirects to Roll, so the Roll captures cover its rendered
destination. Queue's search control is captured with the Queue header; the
standalone `/search` error-state retry shares the same `.action-quiet` primitive
and is covered by the source contract below. Settings is a standalone `/settings`
route, now captured by the follow-up case; the sidebar and mobile More tray are
the remaining user chrome.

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

Screenshots from the shell/route and dialog cases are written to
`frontend/test-results/night-shift-a2/screenshots/`. The follow-up before/after
screenshots are written directly to `before/screenshots/` and
`after/screenshots/` in this evidence directory (see below). Source-string
guards live in `frontend/src/unit/nightShiftQuietChrome.test.tsx` and
`frontend/src/unit/nightShiftPalette.test.ts`.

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

### Follow-up rendered before/after evidence

The `follow-up quiet surfaces keep computed contrast across every viewport band`
case walks the landing demo link, settings sign-out, the identity-inbox utility
link, the History recovery control, the creator view-mode toggle, the Shuffle
confirmation dialog and expanded/collapsed navigation at `1440×900`,
`1024×768`, tablet `820×1180`, `390×844` and `320×568`. For each control it
asserts WCAG AA contrast against the surface actually rendered behind it
(transparent fills use the page or dialog background) and writes:

- `before/screenshots/` and `after/screenshots/` — 57 files each: a cropped
  `*-control-*.png` and a full rendered `*-full-*.png` per surface and viewport,
  five `shuffle-dialog-*.png` files and expanded/collapsed `navigation-*.png`;
- `before/computed-followup.json` and `after/computed-followup.json` — 32
  entries each with the raw computed `fill`, text `color`, `border`, the
  effective `background` and the asserted contrast ratio.

Measured at `1440×900` (RGB values as rendered):

| Surface | Before fill / text | After fill / text | After contrast |
| --- | --- | --- | --- |
| Landing demo link | hover fill `rgb(43,51,64)` / `rgb(238,241,244)` | transparent / muted `rgb(178,189,203)` | 9.43:1 on page |
| Settings sign out | panel fill `rgb(34,40,50)` / `rgb(238,241,244)` | transparent / muted | 9.43:1 on page |
| Identity inbox utility | transparent / primary `rgb(238,241,244)` | transparent / muted | 9.43:1 on page |
| History recovery | transparent / muted | transparent / muted | 9.43:1 on page |
| Creator view mode (selected) | solid primary `rgb(156,219,233)` / `rgb(17,17,17)` | restrained hover fill `rgb(43,51,64)` / comic accent | 8.32:1 |
| Shuffle confirmation | transparent / comic accent | transparent / comic accent | 9.68:1 on dialog |

Both labels are produced by the same spec. `EVIDENCE_LABEL=before` runs against
a checkout of the PR base (`a6cf3d1de`) and retains the baseline readings and
images without asserting the A2 fills; `EVIDENCE_LABEL=after` runs against this
branch and enforces them:

```sh
BASE_URL=http://127.0.0.1:<port> EVIDENCE_LABEL=<before|after> \
  pnpm --dir frontend exec playwright test \
  src/test/night-shift-quiet-chrome.spec.ts --project=chromium --workers=1 \
  -g "follow-up quiet surfaces"
```

The audited set therefore covers Roll, Queue, History and Reading Lists at all
five viewports (`computed-styles.json`), the public first-paint shell and login
(`computed-colors.json`, with the A1 PNGs retained under
[`night-shift-a1`](../night-shift-a1/README.md)), and every changed follow-up
surface in the before/after screenshots above.

## Unverified states

Deployment and authenticated production verification are outside this child;
the parent #6040 retains that acceptance. The Identity Inbox fixture has no
unresolved mappings, so its item-level Confirm/Reject/Defer/Skip actions were
not exercised in the browser; their quiet treatment is covered by the source
contract in `frontend/src/unit/nightShiftQuietChromeSurfaces.test.tsx`, while
the page shell and utility link were captured at all five viewports. Search,
CBL and planner utilities changed through the same shared `.action-quiet`
primitive and are covered by that source contract and the shared-surface
rendered cases, not by dedicated screenshots here. No owner reading, rating or
queue data was touched: browser fixtures are synthetic users in a disposable
local database.
