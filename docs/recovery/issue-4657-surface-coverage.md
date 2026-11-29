# Issue #4657 — recovery control surface inventory

> Scope note: this is an integration inventory, not a new control implementation. Every
> recovery action below is an already-delivered control from #4445/#4450/#4652–#4656.
> This PR only mounts the missing entry point and verifies the cross-surface journeys.

## Controls delivered before this PR

| Named control | Existing surface / component | Current React route |
| --- | --- | --- |
| Review reading order | `frontend/src/components/ReadingListReader.tsx` (`AuthoredOrderExplanation`, `readingRecoveryLinks`) | `/reading-lists/:id?view=reader` |
| Map exact issue | `frontend/src/components/ComicIssueMappingAction.tsx` → `frontend/src/components/ComicVineSearchDialog.tsx` | issue cards on `/thread/:id`, `/roll`, `/queue` |
| Fix number alias | `frontend/src/components/ComicIssueCard.tsx` (alias editor), `frontend/src/components/IssueCorrectionDialog.tsx` | issue cards on `/thread/:id`, `/roll` |
| Resolve duplicate | `frontend/src/pages/DuplicateReconciliationPage.tsx` (preview, apply, undo) | `/duplicate-reconciliation` |
| Undo last bulk action | `frontend/src/pages/HistoryPage.tsx`, `frontend/src/pages/QueuePage/QueueBulkReadOperations.tsx` | `/history`, `/queue` |
| Edit blocked prerequisite | `frontend/src/components/ReadingListReader.tsx` → `frontend/src/utils/boundaryEditorRoutes.ts` | `/thread/:id?prerequisites=1` |
| Cycle repair | `frontend/src/components/ReadingGraphProblemCard.tsx` | `/roll`, `/thread/:id`, `/queue`, Reading List reader |
| Completed/removed Queue search | `frontend/src/pages/QueuePage/QueueList.tsx`, `frontend/src/pages/QueuePage/useQueueCompletedSearch.ts` | `/queue` |
| Sibling mapping preview | `frontend/src/components/SiblingSeriesMappingOffer.tsx` inside `frontend/src/components/ComicVineSearchDialog.tsx` | issue cards on `/thread/:id`, `/roll` |

`frontend/src/utils/recoveryActions.ts` owns the routing vocabulary for the six named
links; `frontend/src/components/RecoveryActionLinks.tsx` renders them. Labels never carry
a raw backend id; ids live only in the route, as with every other canonical issue deep link.

## Gaps found on main and closed here

- **Reading List reader → Undo last bulk action.** The banner and rows already offered the
  other five named links, but an owner who had just bulk-completed a series had no undo
  entry point from the list where the problem surfaced. `frontend/src/components/ReadingListReader.tsx`
  now derives `undoAvailable` from the owner's local bulk-read receipt and passes it to the
  same shared `readingRecoveryLinks` helper. No undo implementation is forked:
  `frontend/src/pages/HistoryPage.tsx` remains authoritative and the link targets `/history`.
- **Queue search dropped completed/removed matches when active hits existed.** The
  empty-search state listed them, but a search with both live and inactive hits silently
  hid the completed/removed rows. `frontend/src/pages/QueuePage/QueueList.tsx` now renders
  the same labelled `Review reads` / `Restore unread` / `Open removed` controls alongside
  active results, with stable test ids; `frontend/src/unit/QueueList.recovery-search.test.tsx`
  covers both the empty-active and mixed-result cases.
- **Authored-order explanation had no stable hook for its conflict message.**
  `frontend/src/components/AuthoredOrderExplanation.tsx` now labels each explanation row
  with `authored-order-conflict-message`, covered by
  `frontend/src/unit/AuthoredOrderExplanation.test.tsx` and the synthetic journey spec.
- **No end-to-end proof of the whole journey.** `frontend/src/test/__fixtures__/issue-4657-recovery-journey.spec.ts`
  now drives synthetic fixtures through alias correction, exact match, safe sibling preview
  and approval, duplicate preview/apply/undo, reopening an accidental bulk completion on
  History, a cycle rejected before commit, a reviewed authored-order replacement, and a
  return to Roll eligibility with unchanged authored order. Keyboard entry and a 390px
  viewport are exercised in that flow. It lives in the fixture tree because every `/api/**`
  response is synthetic: the live-route census excludes fixture trees, so this fully mocked
  spec is not counted as a first-party caller and the bot-owned census artifacts remain
  byte-identical to the ones regenerated on `main`.

## Coordination boundaries

- Shared card actions stay owned by #4445/#5904/#5905; this PR reuses
  `frontend/src/components/ComicIssueMappingAction.tsx` and the existing dialogs rather than
  adding a Roll-only parallel dialog.
- No recovery affordance was added to `/continuity-plans` pages (#3678 retires that UI).
- Every browser fixture is synthetic: no real title, issue id, account data or production
  database is read or changed.
