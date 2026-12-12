# Issue #6725: integrated cover request budgets and warm navigation

Part of [#6719](https://github.com/JoshCLWren/comic-pile/issues/6719). This
directory records how the integrated cover regression is executed and how a
reader can repeat it against production without changing owner data.

## Automated guards

| Spec | Canonical behavior | What it proves |
| --- | --- | --- |
| [`issue-6725-cover-request-budget.spec.ts`](../../../frontend/src/test/issue-6725-cover-request-budget.spec.ts) | `COVER-BUDGET-001` | The Reading Lists index sends one bounded card batch of at most 30 exact preview ids for six visible lists, opens zero full readers, renders compact `scale_small` strips at stable 44x66 geometry, and only the explicitly opened list uses the canonical reader. Library search keeps distant offscreen covers unrequested until they scroll into view. |
| [`issue-6725-cover-consumer-variants.spec.ts`](../../../frontend/src/test/issue-6725-cover-consumer-variants.spec.ts) | `COVER-BUDGET-001` | The ambient showcase requests only the selected scene at `loading=lazy` / `fetchpriority=low`; History collapses repeated rows into one sorted compact card batch and keeps a missing-art row as a placeholder; Queue series frames request `scale_medium` while a series with no confirmed art renders its placeholder instead of a substitute cover; the Roll pool stays compact while Rate upgrades only the winner from warm medium to the provider original. |
| [`issue-6725-warm-cover-navigation.spec.ts`](../../../frontend/src/test/issue-6725-warm-cover-navigation.spec.ts) | `COVER-WARM-001` | A→B→A: the exact compact variant repaints with no spinner or fade and no second transfer, while the Queue's standard frame requests its own `scale_medium` URL. A failed cover stays hidden (never stale art) and retries in a fresh document. An explicit cover correction first reports a truthful provider failure with Retry, then persists a genuinely different asset and invalidates the old projection. |

All provider artwork is deterministic intercepted SVG with real intrinsic
dimensions and cache headers; no external CDN, account, or database is needed
for these three specs.

## Measured request shapes

These are the shapes the guards assert, not latency measurements:

- Reading Lists index: one `GET /api/v2/reading-lists`, one
  `POST /api/v2/issues/cards` with at most 30 sorted preview ids, zero
  `GET /api/v2/reading-lists/{id}/reader`.
- Opened Reading List: one canonical reader GET (plus one bounded card batch);
  every transit stop binds the compact provider URL.
- History: one activity page and one sorted card batch for the visible owned
  issue ids; rows without an owned issue add no cover.
- Ambient showcase: one showcase read; only the current scene's covers are
  mounted, all lazy and low priority.
- Queue: one thread page; standard series frames request `scale_medium`, and a
  missing cover requests nothing.
- Roll/Rate: pool faces request `scale_small`, the winning Rate surface keeps
  its warm `scale_medium` art and upgrades only that exact issue to `original`.
- Warm navigation: the same exact URL transfers once; a different rendered size
  is a separate URL, never a substituted issue.

Production CDN and provider latency are **not** measured or claimed here.
Cross-origin resource timing may be unavailable without `Timing-Allow-Origin`,
so use DevTools or a HAR capture rather than `performance.getEntriesByType`.
The parent #6719 owns authenticated deployed acceptance.

## Run the guards at an exact head

Follow the slot-safe runtime in
[`docs/E2E_CHROMIUM_REGRESSION.md`](../../E2E_CHROMIUM_REGRESSION.md), then from
`frontend/` either run the inventory lane:

```bash
E2E_SELECTOR_PYTHON="$PWD/../.venv/bin/python" \
  node scripts/e2e-regression.mjs --scope p1-p2 --list
E2E_SELECTOR_PYTHON="$PWD/../.venv/bin/python" \
  node scripts/e2e-regression.mjs --scope p1-p2 --skip-build
```

or the three specs directly against the same served origin:

```bash
BASE_URL="http://127.0.0.1:9000" \
  pnpm exec playwright test \
  src/test/issue-6725-cover-request-budget.spec.ts \
  src/test/issue-6725-cover-consumer-variants.spec.ts \
  src/test/issue-6725-warm-cover-navigation.spec.ts \
  --project=chromium
```

Chromium is mandatory. Firefox is an optional diagnostic only.

## Repeatable production procedure

Use a normal signed-in browser with its ordinary HTTP cache enabled. This is
read-only browsing plus the ordinary reads a reader would perform; never edit
or delete owner data just to test.

1. Open DevTools → Network, enable **Preserve log**, disable throttling, keep
   **Disable cache** off, and confirm the browser cache is enabled. Record the
   exact issue id and its rendered cover URLs as you go.
2. Cold traversal: in a fresh tab (or after clearing only the site cache),
   visit Roll, Queue, Library results, the Reading Lists index, one opened
   Reading List reader/transit view, History, the creator showcase, and Rate /
   cover viewer. For each screen capture the image waterfall, initiator, status,
   and cache column (`from memory cache`, `from disk cache`, or a network
   status), plus the API response timing for the screen's collection and card
   reads.
3. Warm traversal A→B→A: return to the first screen through in-app navigation,
   then leave and return again. The same exact cover variant should repaint
   without a spinner or fade and should show a cache hit rather than a second
   transfer. A screen that legitimately renders a larger size may show a
   separate provider URL; that is expected, while a different issue's artwork
   is not.
4. Export a HAR for any surprising request. Compare HTTP request count,
   transferred bytes, metadata timing, and decode/paint separately; a cache hit
   can still have decode cost.
5. Record the browser, viewport, exact issue ids, cover URLs, HAR filename, and
   API timings in the issue or PR handoff. Do not claim CDN speed without data,
   and do not attach owner data or credentials.
