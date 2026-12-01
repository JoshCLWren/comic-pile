# Issue #6034 Night Shift evidence — Reading Lists and CBL sources

## What was exercised

The focused Chromium spec
`frontend/src/test/issue-6034-night-shift-reading-lists.spec.ts` drives the real
canonical surfaces at desktop (`1440×900`), tablet (`1024×768`), mobile
(`390×844`) and narrow (`320×700`) widths. It uses deterministic fixtures at the
HTTP boundary only: no owner data is seeded, no command is committed, and no
shared account is touched.

The API fixtures carry exact provider URL strings from the issue-card read
model, including four distinct real Comic Vine cover URLs. Real cover bytes were
captured once into `frontend/src/test/fixtures/issue-6034/` and the browser test
serves those bytes locally with CORS headers. The test never calls Comic Vine.
Every populated screenshot case asserts a cover's `naturalWidth > 0`, so the
artwork is rendered pixels rather than a broken image or a decorative
placeholder.

The tested surfaces are:

- `/reading-lists` — one summary request, at most six bounded canonical reader
  requests, and one shared `POST /v2/issues/cards` batch cover the visible
  saved-list gallery. Unattached lists remain visible with strict/loose state,
  real cover strips and progress.
- `/reading-lists/:id` opened through **Read this list** — the canonical
  `GET /v2/reading-lists/:id/reader` projection drives the hero, next required
  issue, all currently eligible loose entries, ordered sequence badges,
  availability reasons and empty/complete states. Strict blocked entries stay
  labelled **Waiting** and are never advertised as **Next required**.
- `/cbl-sources?list=77` — the adoption preview renders covers only for rows
  with a resolved canonical issue. The unresolved source row stays visible in
  the checklist but contributes no cover and no request.

No closure of a 30+ issue list is inferred: the gallery reads only the first six
lists from the one summary response, so it never fans out across the whole
library.

## Semantic Night Shift presentation

The new cards, hero, cover strips and status badges consume only semantic
`--theme-*` tokens; no component in this slice contains a literal color. The
browser spec samples the rendered gallery and asserts:

- `--theme-bg-panel` resolves to `#222832` and the panel paints
  `rgb(34, 40, 50)`;
- `--theme-continuity-accent` resolves to `#c1a7f5`.

The page, nav, hover, border, text, primary and action-foreground roles remain
the established Night Shift tokens from `docs/FRONTEND_VISUAL_GRAMMAR.md`; this
slice did not add a theme selector, flag, global CSS rule or shared primitive
change.

## Run

```sh
cd frontend
pnpm run build
pnpm exec vite --host 127.0.0.1 --port 5191 --strictPort
BASE_URL=http://127.0.0.1:5191 pnpm exec playwright test \
  src/test/issue-6034-night-shift-reading-lists.spec.ts --project=chromium --workers=1
```

This worktree's Vite port was `5191`; substitute the local worktree port when
reproducing elsewhere. Result at the recorded head: **4 passed**.

## Screenshot matrix

| Case | Viewport | Screenshot |
| --- | --- | --- |
| Saved-list gallery, real covers | desktop 1440 | `screenshots/index-populated-desktop-1440.png` |
| Saved-list gallery, real covers | tablet 1024 | `screenshots/index-populated-tablet-1024.png` |
| Saved-list gallery, real covers | mobile 390 | `screenshots/index-populated-mobile-390.png` |
| Saved-list gallery, real covers | narrow 320 | `screenshots/index-populated-narrow-320.png` |
| Strict detail: next required plus blocked entry | desktop 1440 | `screenshots/detail-strict-desktop-1440.png` |
| Strict detail: next required plus blocked entry | tablet 1024 | `screenshots/detail-strict-tablet-1024.png` |
| Strict detail: next required plus blocked entry | mobile 390 | `screenshots/detail-strict-mobile-390.png` |
| Strict detail: next required plus blocked entry | narrow 320 | `screenshots/detail-strict-narrow-320.png` |
| Loose detail: two eligible entries, no single next | desktop 1440 | `screenshots/detail-loose-desktop-1440.png` |
| Loose detail: two eligible entries, no single next | tablet 1024 | `screenshots/detail-loose-tablet-1024.png` |
| Loose detail: two eligible entries, no single next | mobile 390 | `screenshots/detail-loose-mobile-390.png` |
| Loose detail: two eligible entries, no single next | narrow 320 | `screenshots/detail-loose-narrow-320.png` |
| Empty saved-list state | desktop 1440 | `screenshots/index-empty-desktop-1440.png` |
| CBL adoption preview cover strip | desktop 1440 | `screenshots/cbl-preview-desktop-1440.png` |
| CBL adoption preview cover strip | mobile 390 | `screenshots/cbl-preview-mobile-390.png` |

## Complementary deterministic coverage

- `frontend/src/unit/readingListNightShiftPresentation.test.tsx` verifies the
  canonical next-required hero, loose multiple-eligible state, empty and
  complete states, unattached saved lists, real cover strings, bounded reader
  requests and exactly one card batch for the gallery.
- `frontend/src/unit/CblAdoptionCoverStrip.test.tsx` verifies one bounded card
  batch from canonical/resolved issue IDs, omission of rows without real cover
  art, and no decorative placeholder when no match has cover art.
- `frontend/src/unit/ReadingListReader.test.tsx` and
  `frontend/src/unit/CblBrowserPage.test.tsx` preserve the pre-existing reader,
  authoring and commit behavior contracts.

## Not claimed

- No deployed authenticated production acceptance was performed locally.
- No owner reading, queue, rating, list or preference data was mutated.
- Shared A2 surface treatment remains owned by #6043 / PR #6135 and is not
  included here.
- Matching, graph and overlap-resolution behavior was not reimplemented; the
  page continues to consume the server's canonical read models and commands.
