# Recovery control coverage per reader surface (#4657)

Audit of what is mounted on `main` today, so later work closes real gaps instead of
rebuilding delivered controls. Documentation only: no control, alias, duplicate, edit, undo
or graph implementation is proposed here. Examples use synthetic labels ("Series A",
"Series B") and repository paths only.

All paths are relative to `frontend/src/`.

## Delivered controls

| Control | Implementation |
| --- | --- |
| Shared issue-card mapping action (Map / Change) | `components/ComicIssueMappingAction.tsx`, mounted by `components/ComicIssueCard.tsx` |
| Compare issue numbers (existing aliases are read-only; no manual alias editor, #6738) | `components/ComicIssueMappingAction.tsx`, `components/IssueCorrectionDialog.tsx`, `components/ContinuityCorrectionDialog.tsx` |
| Sibling series mapping offer | `components/SiblingSeriesMappingOffer.tsx` (via `components/ComicVineSearchDialog.tsx`), `components/QueueMapSeriesDialog.tsx`, `components/QueueBulkMapSeriesDialog.tsx` |
| Duplicate reconciliation with preview and undo | `pages/DuplicateReconciliationPage.tsx` (route `/duplicate-reconciliation`), `pages/QueuePage/PotentialDuplicateAdvisory.tsx` |
| Series-edit order-effect preview with undo | `pages/QueuePage/IssueStructurePreviewModal.tsx`, `pages/QueuePage/useIssueStructurePreview.ts` |
| Reviewable, reversible bulk read and complete | `pages/QueuePage/QueueBulkReadOperations.tsx`, `hooks/useBulkReadOperations.ts` |
| Dependency-cycle isolation with in-app repair | `components/ReadingGraphProblemCard.tsx` (preview first, then confirm) |
| Reading-boundary editor deep links | `components/ReadingBoundaryExplanation.tsx`, `utils/boundaryEditorRoutes.ts` |
| Named recovery links (route to the controls above) | `utils/recoveryActions.ts`, `components/RecoveryActionLinks.tsx` |
| Authored-order vs numbering explanation | `components/AuthoredOrderExplanation.tsx` |
| Blocker list | `components/EligibilityExplanation.tsx` |
| Completed/removed series with Review reads and Restore unread | `pages/QueuePage/QueueList.tsx` |

`readingRecoveryLinks` is the single classifier from a blocker reason to a recovery kind
(`review-reading-order`, `map-exact-issue`, `fix-number-alias`, `resolve-duplicate`,
`undo-bulk-action`, `edit-blocked-prerequisite`). Unknown reasons produce no link.

## Surface matrix

Legend: **M** mounted, **-** not mounted. "Link" means a `RecoveryActionLinks` row; "Boundary" means
`ReadingBoundaryExplanation` with editor links.

| Control | Reading List reader | Reading List editor | Queue | Roll | Thread detail | Issue cards |
| --- | --- | --- | --- | --- | --- | --- |
| Mapping action | - | - | M (series dialogs) | M (`ComicPillar`) | M (via cards) | M (shared) |
| Number alias / exact match | - | - | - | M (`ReadingContextPillar`) | M (via cards) | M (shared) |
| Duplicate resolution | Link | - | M (advisory) | - | - | - |
| Order-effect preview + undo | - | - | M | - | - | - |
| Bulk read review / undo | Link | - | M | - | - | - |
| Cycle repair card | M | - | M | M | M | - |
| Boundary editor links | - | - | M | M (`OptionalReadingCards`) | M | - |
| Named recovery links | M | - | - | - | - | - |
| Authored-order explanation | M | - | - | - | - | - |

## Surfaces

### Reading List reader

- Route: `/reading-lists/:id`. Mounted by `components/CustomCBLBuilder.tsx`, which renders `components/ReadingListReader.tsx` (the editor and reader share one page).
- Mounts: `ReadingGraphProblemCard`, `RecoveryActionLinks` (twice: first-actionable block and per-entry blocked rows), `EligibilityExplanation`, `AuthoredOrderExplanation`, `ReaderIssueActions` and `ReadingListEntryCard` for issue cards.
- Empty or blocked copy:
  - "Loading Reading List…" and "Unable to load this Reading List." with a "Retry list" button.
  - "Nothing available right now. Start here: Series A #N" plus the first blocking reason and the recovery links.
  - Step labels: "Completed", "Skipped in this list", "Next required", "Waiting", "Eligible".
- Gaps: none known. This is the reference surface for the recovery-link pattern.

### Reading List editor

- Route: `/reading-lists` and `/reading-lists/:id` (`pages/ReadingListEditorPage.tsx` → `components/CustomCBLBuilder.tsx`).
- Mounts: `ReadingListSeriesSkipControls`, `CustomCBLChangePreview`, `ReadingGraphOverlapDialog` (from `pages/CblBrowserPage.tsx` for CBL adoption).
- Copy: the editor shows the authored order and change previews. It does not render the authored-order-versus-numbering explanation; only the reader does.
- Gap A: when Series A's authored order disagrees with its issue numbering, the editor offers no reviewed, reversible correction. Blocker not explained: "authored order disagrees with numbering". Closed by #6157.

### Queue

- Route: `/queue` (`pages/QueuePage/QueuePage.tsx`).
- Mounts: `ReadingGraphProblemCard`, `QueueBulkReadOperations` (review/undo), `QueueBulkMapSeriesDialog`, per-row `QueueMapSeriesDialog`, `PotentialDuplicateAdvisory`, `IssueStructurePreviewModal`, and `ReadingBoundaryExplanation` plus `EligibilityExplanation` in `pages/QueuePage/QueueThreadCard.tsx` for blocked rows.
- Completed and removed series: `QueueList.tsx` renders "Review reads" and "Restore unread".
- Copy:
  - Blocked row: boundary summary with "Edit …" editor links; fallback "Read Series A #N first." or "Waiting for reading requirements", then "Show all reading requirements" and "Manage prerequisites".
  - Boundary load failure (`QueueBoundaryNotice.tsx`): "Reading boundaries could not be loaded. Rows fall back to their recorded prerequisites." with "Retry reading boundaries".
- Gap B: blocked rows link only to the prerequisite editor. They do not offer the named recovery links (map exact issue, compare issue numbers, resolve duplicate, undo last bulk action) that the Reading List reader shows for the same blocker. Closed by #6158.

### Roll

- Route: `/` (`/roll` redirects). `pages/RollPage/index.tsx`.
- Mounts: `ReadingGraphProblemCard`; `ComicPillar` → `ComicIssueMappingAction`, `IssueCorrectionDialog`, `QueueMapSeriesDialog`; `ReadingContextPillar` → `ContinuityCorrectionDialog`; `OptionalReadingCards` → `ReadingBoundaryExplanation`.
- Empty copy in `pages/RollPage/components/ThreadPool.tsx`:
  - `all_blocked`: "Series are waiting on earlier issues" / "Your in-play series are blocked by an earlier issue. Check your queue to see what needs to be read to unlock the dice." with "Go to Queue".
  - `all_completed`: "Every series is completed" with "+ Add a Series".
  - `all_out_of_pool`: "No series are in play" with "Go to Queue".
  - Empty queue: "Nothing to roll yet".
- Gap C: the `all_blocked` state names neither the first readable comic nor the blocker behind it, and offers no recovery link. Closed by #6156.

### Thread detail

- Route: `/thread/:id` (`pages/ThreadDetailView.tsx`).
- Mounts: `ReadingGraphProblemCard`, `ReadingBoundaryExplanation` (with editor links), `EligibilityExplanation` fallback, and issue cards through `CompactIssueCardTrigger`.
- Copy: "Unable to load reading requirements." with "Retry requirements"; "Loading reading requirements…"; empty labels "Every issue is read" and "Series is inactive".
- Gap B (same as Queue): no named recovery links next to the blocker. Closed by #6158.

### Issue cards

- Shared card: `components/ComicIssueCard.tsx` mounts `ComicIssueMappingAction`; `components/ComicIssueReadingCard.tsx` is used by `ReaderIssueActions.tsx`, `ReadingListEntryCard.tsx`, `CompactIssueCardTrigger.tsx` and `pages/RollPage/components/RollCandidateActionsModal.tsx`.
- Gaps: none in the card itself. The card does not carry blocker copy; surfaces that render a blocker own that copy.

## Cross-surface behavior not verified here

This audit reads mounted code only. It does not verify that Roll, Queue, Reading List and History stay consistent after a recovery dialog is cancelled, fails, is retried, the page reloads, or another tab changes state. That is owned by #6159. Browser coverage of the full recovery journeys is owned by #6160.

## Excluded: legacy continuity-plan reader

`pages/ReadingPlanDetailPage.tsx` (route `/continuity-plans/:id`) and `components/ReadingPlanRecovery.tsx` render the legacy continuity-plan reader. Its empty copy ("This plan has no issues yet. Add material from a source reading order or edit the plan.") and its blocked-next section are recorded as out of scope. The UI is being retired, so it must not gain new recovery affordances, and no sibling child targets it.

## Gap summary

| Gap | Surface | Blocker not explained | Closed by |
| --- | --- | --- | --- |
| A | Reading List editor | Authored order disagrees with numbering | #6157 |
| B | Queue, Thread detail | Mapping, alias, duplicate, bulk-undo blockers show no named recovery link | #6158 |
| C | Roll (`all_blocked`) | First readable comic and its blocker are not named | #6156 |
| D | All surfaces | Consistency after cancel, failure, retry, reload, other tab (unverified) | #6159 |
| E | Browser journeys | Remaining recovery flows lack end-to-end coverage | #6160 |
