# Night Shift A1 browser evidence (#6042)

<!-- docs-path-check: historical -->

Computed colors were captured from the built static bundle in Chromium at
desktop (`1280×900`) and mobile (`390×844`) viewports. `before` is the parent
commit palette; `after` is this change. Source-string checks are in
`frontend/src/unit/nightShiftPalette.test.ts`; rendered assertions are in
`frontend/src/test/night-shift-visual-identity.spec.ts`.

Reproduce the computed-color captures from the repository root:

```sh
cd frontend && pnpm run build
python3 -m http.server 4181 --directory ../static/react
node scripts/capture-night-shift-a1-evidence.mjs before  # run against the parent build first
node scripts/capture-night-shift-a1-evidence.mjs after
```

The `before` and `after` directories contain `computed-colors.json` and PNG
screenshots for the pre-React bootstrap shell plus the public login/first-paint
surfaces at both viewports. Authenticated Roll, Queue, Reading Lists, History,
die, modal, queue loading, error, and focus states are captured by the focused
Playwright run into `frontend/test-results/night-shift-audit/screenshots/`.
The retired `/rate` route redirects to Roll at `/`, so the Roll screenshots
cover its current rendered destination.

## Measured values

| Role | Before | After |
| --- | --- | --- |
| Bootstrap shell | `rgb(32, 36, 45)` / `#20242d` | `rgb(20, 23, 29)` / `#14171d` |
| Navigation surface | `rgb(48, 54, 68)` / `#303644` | `rgb(27, 31, 39)` / `#1b1f27` |
| Panel / bootstrap mark | `rgb(48, 54, 68)` / `#303644` | `rgb(34, 40, 50)` / `#222832` |
| Border / bootstrap mark | `rgb(77, 87, 103)` / `#4d5767` | `rgb(54, 62, 76)` / `#363e4c` |
| Hover surface | `#3b4352` | `#2b3340` |
| Die edge | not defined (face highlight sampled) | `#161c24` |
| Primary text | `#eef1f4` | `#eef1f4` (unchanged) |
| Muted text | `#b2bdcb` | `#b2bdcb` (unchanged) |
| Comic / primary action | `#9cdbe9` | `#9cdbe9` (unchanged) |
| Continuity | `#c1a7f5` | `#c1a7f5` (unchanged) |
| Action foreground | `#111` | `#111` (unchanged) |

The new muted text contrast is 9.43:1 on the page and 7.78:1 on panels; the
lowest audited text role (`--theme-danger`) is 6.88:1 on hover surfaces. Focus
and comic emphasis (`#9cdbe9`) remain above 8:1 on every foundation surface.
