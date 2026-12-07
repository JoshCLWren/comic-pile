# Issue #6369 evidence — Queue and thread detail deslopify

<!-- docs-path-check: historical -->

Before/after captures for the two views changed by this slice, attached to the
PR as required by the issue method. No source outside the slice was modified;
this directory only carries the screenshots.

## Views captured

| View | Route | Files |
| --- | --- | --- |
| Queue | `/queue` | `before/queue-*.png`, `after/queue-*.png` |
| Thread detail (series hero + issue list) | `/thread/:id` | `before/thread-detail-*.png`, `after/thread-detail-*.png` |

Viewports: desktop `1280x900` and phone `390x844`.

## How the captures were made

Both views need an authenticated reader with seeded threads, so they were
captured against the repository's own UI-audit topology
(`docker-compose.ui-audit.yml` + `scripts/generate_ui_audit_ingress.mjs`):
PostgreSQL, migrations, the native Rust roll service, and the ingress that
mirrors production `vercel.json` routing. The Chromium session used the
`authenticatedWithThreadsPage` fixture from `frontend/src/test/fixtures.ts`,
which registers a throwaway user and seeds the same three deterministic
ten-issue threads used by the rendered UI audit. No owner data, shared account
or production database was touched.

- **Queue before** — `rendered-ui-audit-a0b8cf552cf9cbab43b3c403a69858014e01d77f`
  artifact from the `Rendered UI Audit (Chromium)` job on `main` at the merge
  base (`a0b8cf5`, run `47812322515`). Captured at the same two viewports.
- **Queue after** — the same `/queue` route against a local build of this
  branch at the same viewports, same fixture, full page.
- **Thread detail before** — this branch with only
  `frontend/src/pages/ThreadDetailView.tsx` and
  `frontend/src/pages/SeriesDetailHero.tsx` checked out from `main` (`a0b8cf5`).
  The other slice files render only inside `/queue`, so the thread-detail
  pixels are the pre-change view.
- **Thread detail after** — this branch with the slice restored, rebuilt before
  capture.

Every capture waited for `document.fonts.ready` and one animation frame, and
used `animations: 'disabled'`. The temporary capture spec and the Docker stack
were removed afterwards; nothing from them is committed.

## What changed in the pixels

Pixel diff of the committed pairs (channel delta > 12 counts as changed):

| Pair | Size | Changed pixels |
| --- | --- | --- |
| `queue-desktop` | 1280x900 | 19,572 (1.70%) |
| `queue-phone` | 390x844 | 13,941 (4.24%) |
| `thread-detail-desktop` | 1280x900 | 8,266 (0.72%) |
| `thread-detail-phone` | 390x844 | 15,366 (4.67%) |

The visible changes are the ones listed in the issue audit table: section
headings, buttons, form labels and helper copy moved off all-caps/tracking
eyebrows; `✓`/`○`/`⚠`/`🔒`/`🔓`/`🎲`/`🔔`/`😴` text glyphs replaced with
Heroicons or removed where the label already names the action; no layout,
color token or interaction changed.

## Contrast

Body and metadata text touched by the slice was checked against the Night
Shift surfaces (`--theme-bg-page #14171d`, `--theme-bg-nav #1b1f27`,
`--theme-bg-panel #222832`, `--theme-bg-hover #2b3340`). Lowest ratio is
`--theme-text-dim` on hover at **6.19:1**; every touched text role clears the
4.5:1 requirement. Full table is in the audit comment on issue #6369.
