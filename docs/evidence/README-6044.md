# Issue #6044 browser evidence

## What was exercised

The focused Chromium spec
`frontend/src/test/issue-6044-comic-faced-solids.spec.ts` drives the devtools
`DicePlayground` fixture through the **production `Dice3D` renderer**. The
fixture supplies distinct deterministic cover data URIs through the same
optional `faceArt` descriptor used by `RollPage`; it does not add a production
flag, alternate renderer or API call, and it does not touch owner data.

The comic atlas is a standalone module (`frontend/src/components/diceComicAtlas.ts`).
It leaves the numeral atlas and its D2 rim sampling untouched, and reads the
canonical `--die-edge` seam token when present with a local fallback so this
child stays independent of the open A1 foundation PR.

Every case asserts:

- the lazy renderer reached the real WebGL canvas (not the pre-lazy placeholder);
- all artwork requests settled (`data-art-ready="true"`);
- no exact-identity fallback appeared;
- the winner face, exact issue identity (including issue `0`), and
  unused/missing-art state match the authoritative descriptor; and
- the canvas has a live WebGL context and non-zero dimensions.

The screenshots below are captures of the actual WebGL canvas, so the mapped
texture, proportional crop, charcoal seams and settled orientation are visible
as rendered pixels rather than inferred from DOM state.

## Run

```sh
cd frontend
pnpm run build
BASE_URL=http://localhost:5175 pnpm exec playwright test \
  src/test/issue-6044-comic-faced-solids.spec.ts --project=chromium --workers=1
```

This worktree's Vite port was `5175`; substitute the local worktree port when
reproducing elsewhere. Result at the recorded head: **12 passed**.

Observed Chromium renderer: `ANGLE (Intel, Mesa Intel(R) UHD Graphics 630
(CFL GT2), OpenGL 4.6)` through the maintained Playwright Chromium project.

## Screenshot matrix

| Case | Face / pool | Exact identity | State | Screenshot |
| --- | --- | --- | --- | --- |
| D2 front | face 1, full | issue 1001 | art | `issue-6044-d2-face-1-front.png` |
| D2 back / rim | face 2, full | issue 1002 | art | `issue-6044-d2-face-2-back.png` |
| D4 tetrahedron | face 1, full | issue 1001 | art | `issue-6044-d4-face-1.png` |
| D6 cube | face 4, full | issue 1004 | art | `issue-6044-d6-face-4.png` |
| D8 octahedron | face 1, full | issue 1001 | art | `issue-6044-d8-face-1.png` |
| D10 kite solid | face 7, full | issue 1007 | art | `issue-6044-d10-face-7.png` |
| D12 pentagonal solid | face 1, full | issue 1001 | art | `issue-6044-d12-face-1.png` |
| D20 icosahedron | face 17, full | issue 1017 | art | `issue-6044-d20-face-17.png` |
| Partial pool | D12 face 9, half-full pool | none | unused | `issue-6044-partial-d12-unused-face-9.png` |
| Missing art | D6 face 1, occupied but no cover | issue 1001 | missing-art | `issue-6044-missing-d6-face-1.png` |
| Exact issue 0 | D6 face 1, full | issue 0 | art | `issue-6044-zero-issue-d6-face-1.png` |
| Empty pool | D20 face 1, empty | none | unused | `issue-6044-empty-d20-face-1.png` |

## Complementary deterministic coverage

`frontend/src/unit/diceFaceArt.test.ts` covers every occupied face and winning
value on D2/D4/D6/D8/D10/D12/D20, issue `0`, one/partial/full/empty pools,
invalid face descriptors and proportional square crops.
`frontend/src/unit/Dice3D.test.tsx` covers atlas painting, center crop, unused
versus missing-art placeholders, delayed/failed image placeholders, artwork
replacement and texture disposal, WebGL initialization failure and context
loss with exact identity in the fallback.

## Not claimed

- No deployed authenticated production acceptance was performed locally.
- No owner reading, queue, rating or preference data was mutated.
- B2 layout/board removal, B3 motion orchestration and #6031 Rate reveal are
  outside this child and were not changed.
