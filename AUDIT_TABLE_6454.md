# File-by-Pattern Slop Audit — Issue #6454 / PR #6487

## Files audited

- frontend/src/components/Dice3D.tsx
- frontend/src/components/DiceFallbackSurface.tsx
- frontend/src/components/diceArtLayer.ts
- frontend/src/components/diceAtlas.ts
- frontend/src/components/diceComicAtlas.ts
- frontend/src/components/diceGeometryPrimitives.ts
- frontend/src/components/diceMotion.ts
- frontend/src/components/diceProjection.ts
- frontend/src/components/diceRenderConfig.ts
- frontend/src/components/diceShowcase.ts
- frontend/src/components/diceTypes.ts
- frontend/src/components/d10Geometry.ts
- frontend/src/components/ReadingModeLauncher.tsx
- frontend/src/components/ReadingModeQuiz.tsx

## Pattern-by-pattern findings (21 slop patterns)

| # | Pattern | Dice3D.tsx | DiceFallbackSurface.tsx | dice*.ts / d10Geometry.ts | ReadingModeLauncher.tsx | ReadingModeQuiz.tsx | Disposition |
|---|---------|------------|-------------------------|---------------------------|------------------------|---------------------|-------------|
| 1 | Colored stripe on rounded cards | none | none | none | none | none | N/A — no stripes |
| 2 | Borders around every block | none | none | none | none | none | N/A — no nested boxes |
| 3 | Colored italic text for accent | none | none | none | none | none | N/A — no italic accents |
| 4 | All caps label above every heading (eyebrow misuse) | none | none | none | none | none | N/A — no eyebrow labels |
| 5 | Badges and dots that mean nothing | none | none | none | none | none | N/A — no meaningless badges |
| 6 | Monospace labels and inputs | none | none | none | none | none | N/A — no font-mono labels |
| 7 | Numbers written as words | none | none | none | none | none | N/A — digits used throughout |
| 8 | Long titles full of nouns | none | none | none | none | none | N/A — concise titles |
| 9 | Emoji as icons | none | none | none | none | none | N/A — no emoji characters |
| 10 | Placeholders instead of avatars/logos/images | none | none | none | none | none | N/A — no placeholder images |
| 11 | Overstuffed screens | none | none | none | none | none | N/A — focused surfaces |
| 12 | Visual metaphors explained with labels | none | none | none | none | none | N/A — no abstract diagrams |
| 13 | Demos made of text | none | none | none | none | none | N/A — no text demos |
| 14 | Glass cards | none | none | none | none | none | N/A — no backdrop-blur/glass |
| 15 | Same radius and shadow on everything | varied radii (intentional) | none | none | rounded-lg consistent | rounded-lg consistent | Leave — radii match surface purpose |
| 16 | Light gray text on white | none | none | none | none | none | N/A — Night Shift dark theme |
| 17 | Animation and motion with nothing to say | idle tumble + spin + settle | none | none | none | none | Keep — state-driven die motion |
| 18 | Heavy appear animations on every block | none | none | none | none | none | N/A — no reveal-on-scroll |
| 19 | Proof nobody can check | none | none | none | none | none | N/A — no testimonials |
| 20 | Purple gradients | none | none | none | none | none | N/A — no gradients |
| 21 | Glow, neon and grid lines on dark | none | none | none | none | none | N/A — no glow/grid/neon |

## Dice lighting — intentional, preserved

Dice face brightness in `diceArtLayer.ts` line 183: `brightness(0.55 + 0.45 * min(1, facing))` is purposeful die-state lighting. A face's brightness is a graded response to how directly it faces the reader. It is physical lighting of the solid, not decorative glow: bounded (0.55–1.0), face-dependent, and vanishes for edge-on faces. Documented in `frontend/src/unit/Dice3D.art.test.tsx` ("die face lighting follows the presented pose").

Dice atlas colors in `diceRenderConfig.ts` use the canonical Night Shift roles: `--die-light` (#c2e9f1 → backgroundColor), `--die-edge` (#161c24 → edgeColor/borderColor). These are local visual meaning, kept.

## Reading-mode surfaces — eyebrow/migration check

ReadingModeLauncher and ReadingModeQuiz use no eyebrow (uppercase tracking) labels. All labels are sentence-case body text (`Find my reading mode`, `Take the quiz`, `Not now`, `Step 1 of 2`, question prompts). No eyebrow misuse to migrate.

## Motion / prefers-reduced-motion

- `Dice3D` respects `prefers-reduced-motion` via `prefersReducedMotionFallback()` (`diceMotion.ts`) and `reducedMotionRef.current` (`Dice3D.tsx` line 699, 708, 952). Under reduced motion: spin progress = 1 (instant settle), camera framing snaps (no lerp), idle rocking paused (`freeze || lockMotion || reduced || hidden || idlePaused` at line 1028).
- Reading-mode launcher/quiz: no animation added. All motion is state-driven (quiz step transitions, modal open/close via shared `Modal`).

## Changes made by this PR

- `ReadingModeLauncher.tsx`: added focus-visible rings, consistent padding, `action-quiet` class on dismissal control
- `ReadingModeQuiz.tsx`: added focus-visible rings on answer buttons, consistent hover/focus states, `action-quiet` on back button

## Validation

- `pnpm --dir frontend run lint`: 0 errors (only pre-existing warnings in unrelated files)
- `pnpm run lint:anti-slop`: passed
- `pnpm --dir frontend run typecheck`: no errors in changed files (pre-existing missing `src/generated/` artifacts unrelated)
- Related vitest files: 73 passed
- Build: blocked by pre-existing missing gitignored `src/generated/` API artifacts (nativeV2Client/openapi), not by this PR's changes
