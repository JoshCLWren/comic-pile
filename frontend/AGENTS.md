# Frontend agent guidance

The repository-level `../AGENTS.md` rules apply to all frontend work.

- Any change that affects layout, styling, component presentation, responsive
  behavior, dialogs, fixed/sticky chrome, icons or theme usage must read
  [`../docs/FRONTEND_VISUAL_GRAMMAR.md`](../docs/FRONTEND_VISUAL_GRAMMAR.md)
  first.
- Dialogs use `Modal`; menus and popovers use `OverlayPortal layer="menu"`.
  Ad-hoc `fixed inset-0` / `role="dialog"` / `aria-modal` overlays are rejected by
  `src/unit/OverlayConformance.test.tsx`.
- A new `App.tsx` route must be classified in `src/seo/routeSeo.ts`, added to
  `public/robots.txt`, and covered by `seoRouteTable.test.ts` and
  `seoIndexabilityPolicy.test.ts`.
- When changing optional Roll data ownership, run
  `useRollRating.request-scopes.test.tsx`,
  `useRatingView.request-scopes.test.tsx`, and
  `RatingView.optional-cards.test.tsx`.
