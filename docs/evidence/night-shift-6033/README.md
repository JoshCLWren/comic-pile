# Night Shift A3 browser evidence: Queue and series details (#6033)

<!-- docs-path-check: historical -->

Issue-scoped rendered evidence for the cover-first Queue gallery and series
detail header. It follows the [`night-shift-a1`](../night-shift-a1/README.md)
classification: point-in-time evidence preserved for provenance, not active
guidance. The approved visual authority is the full application prototype
committed verbatim at
[`docs/design/comicpile-night-shift-full-app.html`](../../../design/comicpile-night-shift-full-app.html)
(immutable commit `990879f6e43598a50c6438e26196cc6276ca7e4f`, blob
`a29307f493afa80f7893b46a536eec099b5b8f34`). Owner decisions in #6033 and
epic #6040 override illustrative sample actions, stats and placeholder art in
that prototype.

## What was captured

- **Prototype reference** (`prototype/`): the binding design rendered from the
  exact committed HTML at desktop `1440×900`, tablet `820×1180`, mobile
  `390×844` and narrow `320×568` widths, for both the Queue cover gallery and
  the series detail screen. These are the comparison baseline for geometry and
  interaction, not product screenshots and not a runtime route.
- **Implementation** (`screenshots/`): produced by
  `frontend/src/test/night-shift-6033-cover-gallery.spec.ts` against the real
  authenticated product fixtures (disposable fixture users in a local test
  database). The spec captures the Queue at `1440×900`, `1024×768`,
  `820×1180`, `390×844` and `320×568`, plus series detail at desktop, mobile
  and narrow widths. No mock data is injected into the application: covers,
  ordering, availability and actions come from the real read models.
- Each capture asserts document-level containment (`scrollWidth <=
  clientWidth`), the 2/3 cover aspect ratio, the next-in-queue hero, the
  windowed gallery rows, and the exact semantic token values below. The
  prototype's sample "Select" bar is explicitly not recreated: the product's
  real bulk map, exclusion and reviewable-read surfaces remain in place.

Reproduce from the repository root with the Docker test topology:

```sh
make docker-test-up
cd frontend
BASE_URL=http://localhost:8000 pnpm exec playwright test \
  night-shift-6033-cover-gallery.spec.ts --project=chromium
```

## Measured semantic values

The redesign adds no palette: every surface, hover, border and focus value is
an existing `--theme-*` role from #6040. Computed root values are unchanged
from A1/A2 and are asserted by the spec:

| Role | Token | Value |
| --- | --- | --- |
| Page | `--theme-bg-page` | `#14171d` |
| Navigation | `--theme-bg-nav` | `#1b1f27` |
| Panel | `--theme-bg-panel` | `#222832` |
| Comic / primary action | `--theme-comic-accent` | `#9cdbe9` |
| Border | `--theme-border` | `#363e4c` |

Unmapped or unknown series keep a truthful fallback: no cover image, no
fabricated issue number, and no invented mutation target. The cover-led series
header sources its art from the next available issue's already-batched card,
so no per-cover request fan-out is introduced.

## Local execution note

The prototype reference captures in `prototype/` were rendered in Chromium by
the worker that implemented #6033. The implementation screenshots are produced
by the checked-in Playwright spec under the standard CI/Night Shift test
topology; this worker's checkout had no native API on `127.0.0.1:8010` for a
local authenticated capture, so it did not commit locally rendered product
screenshots. The spec is the executable evidence contract and runs in CI.
