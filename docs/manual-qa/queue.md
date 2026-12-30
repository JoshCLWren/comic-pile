# My Comics

**Route:** `/queue`. The queue contains the reader's durable ordered threads. Being present in My Comics is not the same as being eligible in the current Roll pool.

## MQA-QUEUE-001: Ordering and positions persist

**Setup:** Several QA threads with distinct positions.

**Test:** Drag/reorder one and move another to front, then reload My Comics and each thread page.

**Expected:** Displayed positions agree everywhere (My Comics list, Thread page and pending Roll label), persist, and do not duplicate or lose rows. Regression history: #5263, fixed by #5429.

## MQA-QUEUE-002: Move to front affects the bounded pool

**Setup:** An eligible QA thread beyond the chosen die boundary.

**Test:** Move it to front and inspect Roll.

**Expected:** The thread enters the eligible die pool by new queue position; the selected die size remains unchanged.

## MQA-QUEUE-003: Snooze and re-admit

**Test:** Snooze a QA series, inspect its queue/roll state, then use Unsnooze, Reset Dice, or wait for the browser-local midnight expiry.

**Expected:** Excluded series do not roll while excluded, without being deleted or silently re-prioritized; they return when eligible. Temporary snoozes are browser-scoped reroll exclusions that expire at local midnight or on Reset Dice ([#4405](https://github.com/JoshCLWren/comic-pile/issues/4405); UPDATE 2026-11-18). Durable exclusion is Remove from My Comics, which is non-destructive and restorable from the excluded section.

**Unsnooze (UPDATE 2026-11-18, [#4589](https://github.com/JoshCLWren/comic-pile/issues/4589)):** My Comics Unsnooze calls the server: it removes that snooze and, when it was the latest snooze with no later action, restores the series as the pending roll and reverts the die; otherwise it only removes the snooze. See MQA-ROLL-014.

## MQA-QUEUE-004: Blocked differs from out-of-pool

**Setup:** One QA series with an unread prerequisite and a different eligible series outside the die boundary.

**Test:** Inspect labels/explanations and attempt Roll.

**Expected:** True blockers name a real prerequisite; out-of-pool is not mislabeled blocked; neither ineligible series is selected. Only blocked rows carry a status label at all. Unblocked rows keep their real queue position but never show `Next`, `Queued`, `Rollable`, or an `Up next` pointer; the first row is ordinary queue membership, not a promise that Roll will select it ([#6622](https://github.com/JoshCLWren/comic-pile/issues/6622)).

## MQA-QUEUE-005: Mapping health agrees with owned issues

**Setup:** Fully, partly and unmapped QA threads.

**Test:** Compare indicators with their tracked issues; safely map one and revisit My Comics.

**Expected:** Counts reflect real issue mapping state, not title similarity, and refresh after mapping. Fully confirmed series stay unobtrusive.

## MQA-QUEUE-006: Counts, canonical issue numbers, and sort order are truthful

**Setup:** A QA series containing issue #40 among eight owned issues, plus a My Comics with filters and alternate sorts.

**Test:** Inspect My Comics/Roll count labels and issue numbering; switch position, title and recently-added sorts; exercise Reposition from a filtered view.

**Expected:** Canonical issue number and ordinal progress are clearly different (never Issue 40 of 8). Count/copy distinguish zero, one, and many, including Map Series. Reposition uses the series' actual unfiltered My Comics position. In a non-position sort, the interface explains that a position change affects position order, or makes the action unavailable; it must not suggest the current alternate sort will visibly rearrange. Reopening position sort shows the persisted correct rank.

## MQA-QUEUE-007: Search and clear use the latest query

**Setup:** Large QA My Comics with known title matches and a controllably slow search response.

**Test:** Type quickly, clear with the labeled clear control, press Escape while focused in search, then immediately search another title; resolve the older response after the newer one. Check a narrow viewport and keyboard-only use.

**Expected:** Filtering/clear respond within the normal short debounce (under one second in normal local/test conditions), with visible accessible feedback during genuine remote delay. Older responses never overwrite the latest query, result counts, or empty state. Clear and Escape restore the unfiltered series set without mutating My Comics order; focus remains sensible. If a filtered N of M count is shown, both numbers match the actual scope.

## MQA-QUEUE-008: Add/Edit Series drafts are safe and validated

**Setup:** QA series with both read and unread issues and an editable issue range.

**Test:** Make an unsaved change, Cancel, then edit again and attempt to close; stage issue removal; enter Already read as -1, 1.5, an over-maximum value, zero, and the maximum. Attempt to remove a ComicVine mapping.

**Expected:** Cancel discards the draft. Closing a dirty draft asks whether to discard; closing an unchanged draft does not. Staged issue removals clearly occur only on Save, while committed destructive work keeps explicit confirmation. Already read accepts integers from zero through the real maximum inclusive, with inline errors and disabled submit for invalid values, and server-side rejection if bypassed. Mapping removal uses an accessible app confirmation dialog, not a native window.confirm. Cancel/error never mutates persisted issues.

## MQA-QUEUE-009: Sibling mapping suggestions respect canonical identities

**Setup:** QA library with partially mapped issues, duplicate #2 and #20-22 identifiers, and similarly named but distinct ComicVine volumes.

**Test:** Correct one mapping and inspect suggested related issues before accepting any.

**Expected:** Only applicable unmapped or mismatched issues from the same canonical Thread/series are suggested. Stable identities deduplicate suggestions; already-correct issues are excluded or clearly non-actionable. Same-name, wrong-volume, or unrelated Thread issues are not suggested or auto-remapped. No mutation occurs without explicit approval.

## MQA-QUEUE-010: Confirmed edits promptly reconcile visible state

**Test:** Rename a QA series, mark it completed, inspect My Comics and other open surfaces without hard refresh, then repeat while simulating failed mutations and stale query responses.

**Expected:** Confirmed title and active/completed state refresh promptly across affected views, including My Comics position. Targeted cache invalidation prevents stale data from reappearing; failed operations never falsely show committed changes or lose persisted state. No unrelated Thread is affected.

**Tracking:** Approved My Comics/dialog work [#3558](https://github.com/JoshCLWren/comic-pile/issues/3558); related QA regression [#3771](https://github.com/JoshCLWren/comic-pile/issues/3771). Keep separately tracked functional My Comics bugs independent of this usability contract.


## MQA-QUEUE-011: Finished series stay listed and can be extended

**Setup:** QA account with a fully read single-issue series, with its original issue rating recorded.

**Test:** Open My Comics, expand Finished Series, reload and navigate away and back. Choose **Add Back to My Comics** for the finished series, explicitly request one new unread issue in **Issues to Add**, and inspect the expanded series and read history. Independently test **Removed from My Comics → Restore** on a removed (not finished) series.

**Expected:** Completed series remain listed before reactivation (read from the completed collection, not the active-only My Comics rows). **Add Back to My Comics intentionally creates the requested number of new unread issues** and reactivates the expanded series. A finished one-issue series extended by one becomes a two-issue series with its original issue still read and rated, and the new #2 unread (50% complete). Do not report the requested new #2 as a phantom issue. Verify exactly the requested addition is made, without duplicate issues or damaged existing history. In contrast, restoring a **Removed from My Comics** series reactivates its existing issues and does not create new issues. Owner decision 2026-11-20; prior misclassified report [#5611](https://github.com/JoshCLWren/comic-pile/issues/5611). Source: #5171, fixed by #5297.

## MQA-QUEUE-012: My Comics rows show the series cover when a confirmed cover exists

**Test:** Open My Comics with one series whose next unread issue has a confirmed ComicVine mapping carrying a cover, one series whose only confirmed covers sit on later issues, and one series with no confirmed cover. Expand the page at phone and desktop widths.

**Expected:** The series with a confirmed cover shows the provider cover image at the start of its row, using the provider URL unchanged and reserving its frame before load (no layout shift). The later-issue series shows the first confirmed cover by issue position. The series without a confirmed cover shows the shared "No cover" placeholder, not a broken image or an empty gap. Covers never come from unconfirmed candidates.

**Tracking:** Part of the V2 covers work [#5433](https://github.com/JoshCLWren/comic-pile/issues/5433). Other views (Thread detail, History, Sessions, plans, CBL browser, Creators, Crossovers) are not covered by this scenario yet.

## MQA-QUEUE-013: Bulk remove and restore container series from My Comics

**Setup:** An authoritative Reading List containing multiple active series in the My Comics. Include a case where at least one member also belongs to another active list/crossover when possible.

**Test:** From the container page, choose "Remove all series from My Comics" (or equivalent bulk action), review the affected series list, keep any series that should remain in another active context when offered, and confirm. Inspect My Comics active rows, the Removed from My Comics section, and Roll eligibility. Then restore the whole removal group from My Comics and/or restore all from the container action.

**Expected:** The action removes the selected container series from the active My Comics in one operation without deleting issues, read history, ratings, mappings, or Reading List membership. Removed series appear grouped by the removal source in My Comics with group and individual restore available. Restoring returns eligible series to the active My Comics and updates Roll eligibility accordingly. The confirmation waits for overlap checks to complete and does not proceed if those checks fail; series intentionally kept in My Comics remain active.

## MQA-QUEUE-014: Delete series removes events and related rows atomically

**Setup:** QA account with a queued series that has roll events (for example, after a manual roll pick and a remove/restore cycle) and appears in a reading order.

**Test:** From the My Comics row menu choose "Delete series" and confirm "Delete Series" in the "Permanently delete …?" dialog. Reload My Comics and reopen the reading order.

**Expected:** The series disappears from My Comics with no foreign-key error banner. Its issues, reading history, ratings, events and reading-order entries are removed atomically in one transaction, a delete audit event is recorded, and unrelated series are untouched. Source: #5461, fixed by #5468 (renumbered from MQA-QUEUE-012 after main added the covers scenario with that ID).

## MQA-QUEUE-015: Manage a matching series without losing the search

Search for two series with overlapping titles (for example, “black pa”). At 1793×832, 1440×900 and 390×844, check that each matching title, next issue, count and series actions are visible together and the covers keep their proportions. Open the second row's series actions using the keyboard. Choose **Remove from My Comics**, verify the dialog names that exact series, then cancel. Focus, search and scroll position should return unchanged. Clearing the search restores the cover gallery.

## MQA-QUEUE-016: Filter My Comics by tags

**Setup:** Active series where a private tag (for example physical) is assigned to one series, directly to an unread issue of another, and only to a read issue of a third.

**Test:** On phone and desktop, open My Comics, choose **Tags**, select the private tag, then a second tag. Combine with title search, a browse filter and each sort. Remove one chip, then clear the tag filter. Check Roll's saved tag filters afterwards.

**Expected:** The tag control is visible in the My Comics controls without opening the library discovery panel. Selected tags show as removable chips and match any selected tag. Series-level and unread-issue tags match; the read-only tag does not surface its series. Counts describe every matching series, not just the loaded page, and the whole-queue count stays distinct. Clearing tags restores the unfiltered queue and leaves Roll's saved filters unchanged. Source: #8277.
