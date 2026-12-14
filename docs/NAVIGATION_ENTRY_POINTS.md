# Navigation and page entry points

Issue #5437 requires every routed page to be reachable from navigation or a
documented entry point, with no page or endpoint left without a caller. The
top-level navigation intentionally stays compact; these are the decided entry
points for pages that are not direct nav items.

| Route | Entry point | Decision |
| --- | --- | --- |
| `/cbl-sources` | The `CBL sources` item in the More page and the `CBL sources` link in the primary navigation, plus links in the CBL comparison/source panels | CBL sources browse trusted reading-order sources and adopt them into Reading Lists. It is not a top-level browse destination beyond that link; do not add a competing nav item. |
| `/analytics` | Redirect to `/` only | The orphaned Analytics page was deleted in #5446 and its uncalled `GET /api/v2/analytics/metrics` endpoint was retired in this slice. Old bookmarks still land on Roll. |

`/crossovers`, `/crossovers/:group` and the `/continuity-plans...` pages are
retired (#3678) and render the not-found page. Reading intent is authored and
read in Reading Lists (`/reading-lists`, `/reading-lists/:id`); there is no
legacy crossover or Reading Plan discovery surface to link to.

The `/sessions/:id` session page and its History link were removed in #5886;
History rows no longer link to a session detail view.

## Tags

There is no `/tags` route. Tags are managed where they are used: dialogs on
thread and issue views support adding, removing and colouring tags. A dedicated
Tags page (global usage counts, rename/merge/color/delete, links to tagged
items) is deliberately **not** added in this slice. The final no-standalone-Tags-page ruling is recorded in
[`manual-qa/tags.md`](manual-qa/tags.md). The dialogs remain the documented entry
point; do not add a competing Tags page.

## Route inventory

`frontend/src/test/network-budget/routeInventory.ts` mirrors the literal
`<Route path="...">` entries in `App.tsx`. These decisions add and remove no
frontend routes, so that inventory and its request-budget specs are unchanged.
Backend route fragments, the OpenAPI contract and the generated client are
updated in the same slice that retires the analytics endpoint.
