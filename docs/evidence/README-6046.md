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
- The canonical Rate entry, direct Read Now and the single die button are
  unchanged. No feature flag, new API, extra write or new issue was added.
- Parent #6041 was closed earlier on explicit owner direction; this record is
  evidence for the remaining #6046 child contract, not a parent verdict.
