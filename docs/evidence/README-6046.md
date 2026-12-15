# Issue #6046 browser evidence — idle, authoritative settle and warm switch

## What was exercised

The focused Chromium spec `frontend/src/test/issue-6046-roll-motion.spec.ts`
drives the **production Roll page** with deterministic API fixtures:
authoritative `/v2/roll/offer` responses, a bounded scoped die/card pool and
SVG cover data URIs. No owner reading, queue, rating or preference data is read
or written, no `Math.random` winner is involved, and no flag, alternate renderer
or new endpoint is added.

This repairs the matrix committed with #6131 against current `main`: the
every-face idle showcase introduced by #6176 dwells on a face before turning,
and the mobile block needed a touch-enabled context. The spec now reads the
renderer's own clock attributes instead of assuming motion in the first 140 ms.

## Exact settle contract (for #6031 / #6041 handoff)

- One activation → exactly one `POST /api/v2/roll/offer`. `rollGuardRef`
  suppresses repeated taps in the same tick; an already pending offer opens
  Rate without a second command; inspection issues zero writes.
- `snapshotRollFaces()` freezes the one-based face → exact `issue_id` /
  `thread_id` mapping at command time. `resolveRollWinningFace()` prefers the
  returned thread identity, then issue identity, then an in-range result on an
  occupied face; an unmapped/stale result never fabricates a winner.
- The renderer receives one `DiceSpinCommand` with a monotonic `token` and
  reports `onSettled(token, face)` exactly once when that face is upright and
  front-facing. A bounded 1600 ms fallback settles if WebGL never reports;
  reduced motion settles in one frame without a decorative spin.
- Observable signal: `.dice-3d[data-motion]` runs `idle → spin → settled` and
  exposes `data-settled-face`, `data-settled-issue-id`,
  `data-settled-thread-id`, `data-settled-label`, `data-showcase-face` and
  `data-die-rotation`. The persistent `[data-testid="roll-workspace"]` mirrors
  `data-roll-settled-face`, `data-roll-settled-issue-id` and
  `data-roll-settled-thread-id` so the handoff survives the die unmounting into
  Rate. The face geometry is reusable through exported
  `getSettledFaceRotation(face, sides, normals)` (`diceMotion.ts`).

## Warm denomination switch

The mesh rebuild now carries the presented rotation into the newly committed
geometry and face mapping instead of snapping to an unrotated origin, and the
hero camera eases to the new denomination's framing. The browser test switches
d6 → d20, verifies the pose is not reset to `0,0,0`, verifies the caption now
presents a face `of 20` from the new mapping, then performs one authoritative
roll and asserts the exact d20 winner. Unit coverage asserts the carried
rotation and the camera easing directly.

## Run

```sh
pnpm install --frozen-lockfile
cd frontend
pnpm run build
BASE_URL=http://localhost:9000 pnpm exec playwright test \
  src/test/issue-6046-roll-motion.spec.ts --project=chromium --workers=2
```

The built app was served from `static/react` on port 9000. Result at this
revision: **20 passed** (7 denominations × desktop/mobile, bounded full-face
d6 tour, keyboard, reduced motion, hidden-page pause, resize, missing artwork,
WebGL fallback, warm switch). The d6 full-face case installs Playwright's
controlled clock before navigation and advances 12 s of renderer time, so it
observes all six physical faces without a wall-clock wait or another command.

### #6968 refresh (2026-12-15, `53d1ae98db`)

Re-run on current `main` after #6964–#6967 landed and #7039 repaired the
fixture shapes, so the screenshots below show the clock-driven idle
trajectories and the current Roll toolbar rather than the earlier revision:
**21 passed** in Chromium (the original 20 plus the photographic-raster case
below; the idle-face poll timeout was raised from 5 s to 10 s, assertion
unchanged, after the d4 desktop case flaked once under parallel load at the
old timeout and passed on rerun). The same spec was run under Firefox
against the production page with the deterministic fixtures (Desktop Firefox
project, single worker; the committed `playwright.config.ts` defines only
Chromium, so Firefox remains a diagnostic run per repo policy): **21
passed**. The first Firefox run was 12 passed / 8 failed, and every failure
was classified in the harness, not the product: six mobile cases had in fact
settled on the correct comic (their post-test browser-health check tripped
on Playwright's own Juggler "layout was forced" warning from
`chrome://juggler/`, now allowlisted in `src/test/fixtures.ts`), the desktop
d2 case hit the same 5 s face poll described above, and the keyboard case
pressed Enter before the die button had enabled under the slower Firefox
load (the test now waits for the enabled state). No assertion was weakened
and no product code changed for these fixes.

## #6967 compositor presentation timing isolation

[#6967](https://github.com/JoshCLWren/comic-pile/issues/6967) isolated
presentation timing between the WebGL canvas and the DOM art layer with the
paired-marker same-raster technique (GPU rings in the d6 atlas against DOM
dots in the same screenshot; approximately 350 comparable pairs). Findings
([comment](https://github.com/JoshCLWren/comic-pile/issues/6967#issuecomment-7726353693)):

- Every moving capture stayed at or below **1.47 px** paired distance
  (medians 0.2–0.56 px), versus the roughly 5–15 px a single frame of
  GL-vs-DOM lag would produce at tumble/spin angular velocity.
- Headed frame pacing was a clean **16.7 ms** cadence (median = p95, zero
  longtasks) on the production idle tour and authoritative spin, including
  d20; headless quantization was an environment artefact, not product jank.
- **Ruled out**, each toggled independently on the same page/session with no
  separation in distance or pacing: the ancestor `drop-shadow` filter, added
  `will-change` on canvas/art/images, and the per-face `brightness()` filter.
  No renderer change was justified, and none was made.
- Explicit limitation: covers were synthetic SVG data URIs, so decoded-bitmap
  cost at face-assignment time was not stressed, and the owner's exact
  Firefox/Windows path was not reproduced.

## #6968 photographic raster stress

The last limitation above is covered by a new case in the same spec,
`photographic JPEG covers on d20 decode, idle and settle on the exact
winner`. It runs the maximum face count with real photographic JPEG rasters
(the #6034 provider fixtures, 464–771 px wide, served as `image/jpeg` by
local route interception) through the production Roll page: all 20
art-layer images must report `complete` with a decoded `naturalWidth`, idle
motion must visit at least two faces, and one activation must settle on the
exact mapped winner (face/thread 17) with exactly one offer. Screenshots:
`issue-6968-d20-photographic-idle-desktop.png` and
`issue-6968-d20-photographic-settled-desktop.png`.

## Screenshot matrix

| Case | Idle | Settled |
| --- | --- | --- |
| D2 | `issue-6046-d2-idle-desktop.png` | `issue-6046-d2-settled-desktop.png`, `issue-6046-d2-settled-mobile.png` |
| D4 | `issue-6046-d4-idle-desktop.png` | `issue-6046-d4-settled-desktop.png` |
| D6 | `issue-6046-d6-idle-desktop.png` | `issue-6046-d6-settled-desktop.png` |
| D8 | `issue-6046-d8-idle-desktop.png` | `issue-6046-d8-settled-desktop.png` |
| D10 | `issue-6046-d10-idle-desktop.png` | `issue-6046-d10-settled-desktop.png` |
| D12 | `issue-6046-d12-idle-desktop.png` | `issue-6046-d12-settled-desktop.png` |
| D20 | `issue-6046-d20-idle-desktop.png` | `issue-6046-d20-settled-desktop.png`, `issue-6046-d20-settled-mobile.png` |
| Warm d6 → d20 | `issue-6046-warm-switch-d6-to-d20.png` | exact d20 winner asserted in the same case |
| D20 photographic JPEG | `issue-6968-d20-photographic-idle-desktop.png` | `issue-6968-d20-photographic-settled-desktop.png` (exact face/thread 17) |

## Complementary deterministic coverage

- `src/unit/rollSpin.test.ts`: every face of D2/D4/D6/D8/D10/D12/D20, response
  identity vs. reordered pools, issue `0`, partial/one/empty/unused pools and
  unmappable results.
- `src/unit/useRollActions.spin.test.tsx`: one command per activation, duplicate
  taps, rejection/retry, pending/recovered offers, reduced motion, fallback
  settle, obsolete token and cancellation.
- `src/unit/Dice3D.test.tsx`: idle/hidden/reduced-motion phases, all seven
  solids' spin-to-face settle, settled identity attributes, carried rotation
  and eased camera on a warm switch.
- `src/unit/diceShowcase.test.ts`: ordered visits to every occupied face,
  including both ends of the d2 coin.

## Not claimed

- This is browser-fixture evidence from a local built app, not authenticated
  deployed production acceptance; no production revision is asserted here.
  The #6968 criterion "an authenticated production Roll request confirms
  exact winner settle and motion" remains open: it needs a safe fixture
  account, because exercising a roll against the owner's real account would
  mutate real reading history. This PR is therefore Part of #6968, not a
  closure of it.
- The canonical Rate entry, direct Read Now and the single die button are
  unchanged. No feature flag, new API, extra write or new issue was added.
- Parent #6041 was closed earlier on explicit owner direction; this record is
  evidence for the remaining #6046 child contract, not a parent verdict.
