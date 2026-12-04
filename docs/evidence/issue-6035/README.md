# Issue #6035 browser evidence — History and creator discovery

<!-- docs-path-check: historical -->

Issue-scoped rendered evidence for the Night Shift History timeline and the
creator directory, detail and comparison surfaces. It follows the
[`night-shift-6033`](../night-shift-6033/README.md) classification: point-in-time
evidence for provenance, not active visual guidance. The approved authority
remains [`docs/FRONTEND_VISUAL_GRAMMAR.md`](../../FRONTEND_VISUAL_GRAMMAR.md) and
the owner decisions in #6035 / epic #6040.

## What the spec exercises

The focused Chromium spec
`frontend/src/test/issue-6035-night-shift-discovery.spec.ts` drives the real
pages with deterministic HTTP fixtures. No owner data is seeded, no shared
account is touched, and no external provider request is made: the cover bytes
are a local SVG fixture.

- **History** — reader-local date groups, real cover, exact series/issue
  identity, activity kind/time, personal half-point rating, and a legacy event
  with no owned identity that stays readable without a clickable mapping target.
  The spec also changes the activity-type filter (asserting the filtered server
  response), clears it, and completes a persisted reviewable bulk read through
  Undo with its live-region receipt.
- **Creators directory** — real personal averages and sample counts, Browse /
  Discover, comparison selection, and detail navigation at desktop, tablet,
  phone and narrow-phone widths.
- **Creator detail** — personal-vs-public copy and the bounded issue-card cover
  strip. Directory links carry the validated URL `keys` selection into detail,
  and the breadcrumb returns to the directory with that same selection.
- **Creator comparison** — the accessible matrix with scope headers and
  comparable personal metrics.
- **States** — empty History, aborted creator load plus `Try again` recovery,
  and a server-returned search with no matching creators.

Every populated viewport asserts document-level horizontal containment
(`scrollWidth <= clientWidth`). The spec never fetches per-cover resources or
whole-library data.

## Run

```sh
cd frontend
pnpm run build
pnpm exec vite --port 5173 --strictPort
BASE_URL=http://localhost:5173 pnpm exec playwright test \
  src/test/issue-6035-night-shift-discovery.spec.ts --project=chromium --workers=1
```

Result at the recorded head: **7 passed**. Full-page screenshots with
animations disabled are written under
`frontend/test-results/iss6035c/screenshots/` (gitignored build output).

## Screenshot matrix

| Case | Viewport | File |
| --- | --- | --- |
| History timeline | 1440×900 | `history-desktop.png` |
| History timeline | 1024×768 | `history-tablet.png` |
| History timeline | 390×844 | `history-phone.png` |
| History timeline | 320×568 | `history-narrow.png` |
| History empty state | 390×844 | `history-empty-phone.png` |
| History filtered | 390×844 | `history-filtered-phone.png` |
| Reviewable bulk read | 390×844 | `history-bulk-review-phone.png` |
| Creator directory | 1440×900 | `creators-directory-desktop.png` |
| Creator directory | 1024×768 | `creators-directory-tablet.png` |
| Creator directory | 390×844 | `creators-directory-phone.png` |
| Creator directory | 320×568 | `creators-directory-narrow.png` |
| Comparison matrix | 1440×900 | `creators-compare-desktop.png` |
| Comparison matrix | 1024×768 | `creators-compare-tablet.png` |
| Comparison matrix | 390×844 | `creators-compare-phone.png` |
| Comparison matrix | 320×568 | `creators-compare-narrow.png` |
| Creator detail | 1440×900 | `creators-detail-desktop.png` |
| Creator detail | 1024×768 | `creators-detail-tablet.png` |
| Creator detail | 390×844 | `creators-detail-phone.png` |
| Creator detail | 320×568 | `creators-detail-narrow.png` |
| Detail return navigation | 1440×900 | `creators-detail-return-desktop.png` |
| Discover mode | 390×844 | `creators-discover-phone.png` |
| No-results search | 390×844 | `creators-no-results-phone.png` |
| Creator load failure | 390×844 | `creators-error-phone.png` |
| Recovered after retry | 1440×900 | `creators-retry-desktop.png` |

## Acceptance boundary

This evidence covers the deterministic browser contract. Interactive owner QA,
authenticated production acceptance against the deployed SHA, and the MQA IDs
listed on #6035 remain separate acceptance steps.
