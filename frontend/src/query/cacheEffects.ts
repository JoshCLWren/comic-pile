import type { QueryClient } from '@tanstack/react-query'
import type { InfiniteData } from '@tanstack/react-query'
import type { Thread, ThreadListResponse, Issue } from '../types'
import type { IssueListResponse } from '../services/api-issues'
import type { ContinuityPlan } from '../services/api-continuity-plans'
import type { CustomCBL, CustomCBLListItem, ReplacementUndoSnapshot } from '../services/api-custom-cbl'
import type {
  GlobalCblAdoption,
  GlobalCblDefinitionEdit,
  GlobalCblDefinitionList,
} from '../services/api-global-cbl-definitions'
import type { IssueMutationSnapshot } from '../pages/thread-detail/issueMutationState'
import type { RateResponsePayload } from '../types'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import type { DieStateResponse } from '../generated/nativeV2Client'
import { DICE_LADDER } from '../components/diceLadder'
import type { IssueCard, IssueReadRateResponse } from '../services/issueCardsApi'
import { queryKeys } from './queryKeys'
import { isObject } from '../utils/runtimeChecks'
import { isTransientQueryFailure } from './outageRetryBudget'
import { notifyReadingPlansChanged } from './crossTabDataSync'

/**
 * Centralized cache effects for all React Query mutations in ComicPile.
 * 
 * ALL cache writes, invalidations, and optimistic updates must use these helpers.
 * Direct calls to `setQueryData`, `invalidateQueries`, or `removeQueries` outside
 * of this module are prohibited in production code.
 * 
 * Intentional exceptions:
 * - `useRollBootstrap.ts` reconciliation events: The real-time reconciliation system
 *   requires direct `setQueryData` calls to update the bootstrap cache immediately
 *   when external events occur. This is explicitly documented and justified by the
 *   real-time nature of the reconciliation system.
 */

/** Remove session-owned data and cancel queries before another account can read it.
 * QueryClient.clear destroys active queries (including pending retryers) and
 * removes mutation records without refetching authenticated endpoints.
 */
export function clearSessionCache(client: QueryClient): void {
  client.clear()
}

/**
 * Remember one exact provider cover URL for an issue (#6111).
 *
 * Any card projection that already loaded the cover can seed this cache-only
 * entry; later compact surfaces read it instead of re-requesting the card.
 * An absent URL never overwrites a cover loaded earlier in the session.
 *
 * @param client - The app QueryClient.
 * @param issueId - Canonical owned issue id.
 * @param coverUrl - Exact provider URL carried by the loaded card.
 */
export function rememberIssueCover(
  client: QueryClient,
  issueId: number,
  coverUrl: string | null | undefined,
): void {
  if (!Number.isInteger(issueId) || issueId <= 0 || !coverUrl) return
  client.setQueryData(queryKeys.covers.issue(issueId), coverUrl)
}

/** Remember the deployment-wide boundary authority for later route loads. */
export function recordReadingBoundaryEvaluator(
  client: QueryClient,
  evaluator: 'enabled' | 'unavailable',
): void {
  client.setQueryData(queryKeys.dependencies.readingBoundaryEvaluator(), evaluator)
}

/**
 * Refetch active queries that failed during a recognized backend outage.
 *
 * Called exactly once when a request succeeds again (including the single
 * outage probe or an auth recovery). Only queries that currently hold an error
 * result are touched, and TanStack stores one Query per distinct query key, so
 * the reader gets one request per failed key — never one per observer or one
 * per invalidation. In-flight fetches are left alone.
 *
 * @param client - The app QueryClient.
 */
export async function resumeQueriesAfterOutage(client: QueryClient): Promise<void> {
  await client.refetchQueries(
    {
      type: 'active',
      predicate: (query) => {
        if (query.state.status !== 'error') {
          return false
        }
        const error = query.state.error
        // Only refetch transient failures; deterministic 4xx, auth errors, and
        // canceled requests are left to the user or manual retry.
        return isTransientQueryFailure(error)
      },
    },
    { cancelRefetch: false },
  )
}

export type ThreadCacheRollback = () => void

export function optimisticallyUpdateThreadCache(
  client: QueryClient,
  threadId: number,
  update: (thread: Thread) => Thread,
): ThreadCacheRollback {
  const detailKey = queryKeys.thread.detail(threadId)
  const summaryKey = queryKeys.thread.summary(threadId)
  const previousDetail = client.getQueryData<Thread>(detailKey)
  const previousSummary = client.getQueryData<Thread>(summaryKey)

  if (previousDetail) {
    client.setQueryData(detailKey, update(previousDetail))
  }
  if (previousSummary) {
    client.setQueryData(summaryKey, update(previousSummary))
  }

  return () => {
    if (previousDetail) {
      client.setQueryData(detailKey, previousDetail)
    } else {
      client.removeQueries({ queryKey: detailKey, exact: true })
    }

    if (previousSummary) {
      client.setQueryData(summaryKey, previousSummary)
    } else {
      client.removeQueries({ queryKey: summaryKey, exact: true })
    }
  }
}

export interface ApplyRatedThreadCacheOptions {
  /**
   * When false, mark the Roll bootstrap stale without refetching active
   * observers. Roll rating flows that fetch/publish the authoritative
   * bootstrap themselves should disable auto-refetch to avoid duplicates.
   */
  refetchRollBootstrap?: boolean
}

export async function applyRatedThreadCache(
  client: QueryClient,
  thread: RateResponsePayload,
  options: ApplyRatedThreadCacheOptions = {},
): Promise<void> {
  const { refetchRollBootstrap = true } = options
  // The native PATCH writer returns issue/thread progress, not a complete
  // ThreadResponse. The compatibility adapter fills other fields solely for
  // legacy callers. Never overwrite real cached thread metadata, queue rank,
  // timestamps, or ownership flags with those non-authoritative placeholders.
  const mergeProgress = (cached: Thread | undefined): Thread | undefined => {
    if (!cached) return undefined
    return {
      ...cached,
      issues_remaining: thread.issues_remaining,
      status: thread.status,
      last_rating: thread.last_rating,
      reading_progress: thread.reading_progress,
      next_unread_issue_id: thread.next_unread_issue_id,
    }
  }
  client.setQueryData<Thread>(queryKeys.thread.detail(thread.id), mergeProgress)
  client.setQueryData<Thread>(queryKeys.thread.summary(thread.id), mergeProgress)

  // #2720: seed the session last-read projection from the committed rate
  // response before the authoritative bootstrap refresh lands. Only write when
  // the server actually sent a record, so a response without reconciliation
  // data cannot clobber a newer last read already in the cache.
  const lastRead = thread.roll_reconciliation?.last_read
  if (lastRead) {
    client.setQueryData(queryKeys.roll.lastRead(), thread)
    const bootstrap = client.getQueryData<RollBootstrapResponse>(queryKeys.roll.bootstrap())
    if (bootstrap) {
      client.setQueryData(queryKeys.roll.bootstrap(), { ...bootstrap, last_read: lastRead })
    }
  }

  await Promise.all([
    // A rating writes a new "After rating" snapshot (#3468). Both snapshot
    // lists read the same rows, so they must stop serving the pre-rating
    // state the moment the rating commits.
    client.invalidateQueries({ queryKey: queryKeys.undo.all }),
    client.invalidateQueries({ queryKey: queryKeys.session.snapshotsAll() }),
    // A rating marks the current issue read, which can clear (or create) a
    // canonical reading blocker for any series. Every reading-boundaries read
    // lives under this prefix, so refresh it with the rest of the read state.
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    // A final rating can move an active series into Finished Series.
    ...(thread.status === 'completed'
      ? [client.resetQueries({ queryKey: queryKeys.completed.pages() })]
      : []),
    // Rating/read progress must reconcile every open view (Queue counts/rows,
    // Roll pool/bootstrap, History/activity, and plan/list reader blockers)
    // without requiring a hard reload.
    // Rating reorders the Queue, so the paginated loader is reset (not just
    // invalidated) to avoid refetching loaded pages through stale cursors
    // (#933). Other read/progress flows keep ordinary invalidation semantics.
    invalidateAfterReaderProgress(client, { refetchRollBootstrap, resetQueue: true }),
  ])
}

export async function applyUpdatedThreadCache(
  client: QueryClient,
  thread: Thread,
): Promise<void> {
  client.setQueryData(queryKeys.thread.detail(thread.id), thread)
  client.setQueryData(queryKeys.thread.summary(thread.id), thread)

  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
    ...(thread.status === 'completed'
      ? [client.resetQueries({ queryKey: queryKeys.completed.pages() })]
      : []),
    client.invalidateQueries({
      queryKey: queryKeys.roll.bootstrap(),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
  ])
}

/** Reopen a manually selected series after tracking migration. */
export async function invalidateDirectReadIssueSelection(
  client: QueryClient,
  threadId: number,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.thread.nextUnreadIssue(threadId) }),
    client.invalidateQueries({ queryKey: queryKeys.thread.directReadBrowse(threadId) }),
  ])
}

export async function invalidateAfterIssueEdit(
  client: QueryClient,
  threadId: number,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({
      queryKey: queryKeys.thread.issuePages(threadId),
    }),
    // Issue mutations can change which issues carry confirmed provider
    // credits; refresh the bulk creator-credits map alongside the pages.
    client.invalidateQueries({
      queryKey: queryKeys.thread.issueCreators(threadId),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.thread.detail(threadId),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.thread.summary(threadId),
      exact: true,
    }),
    // Read/progress edits can change Queue, Roll, History, session snapshots,
    // and plan/list reader state across already-open views.
    invalidateAfterReaderProgress(client),
  ])
}

/**
 * Publish the committed logical die a successful Roll write returned.
 *
 * The die-state read is refetched after every die-changing write, but a slow
 * or failed refetch must never leave the header on the pre-write die or on a
 * fabricated d6 (#6029). The write's own response is authoritative for the die
 * it committed, so it seeds the cache first; the refetch then only confirms it.
 * It also stamps the write time, so the Roll pool never shows a projection
 * fetched before the write as if it were current.
 */
export function markRollCommittedWrite(client: QueryClient): void {
  // Every pool projection fetched before this moment is pre-write state. An
  // in-flight read started before the write could still land afterwards and
  // look current, so it is cancelled; only reads started from here count.
  void client.cancelQueries({ queryKey: queryKeys.roll.bootstrap(), exact: true })
  void client.cancelQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
  client.setQueryData(queryKeys.roll.committedWriteAt(), Date.now())
}

/**
 * Mark a committed write whose pool is unchanged (a plain roll, with no passed
 * series). The board may hold its last ready faces while the reads refresh;
 * every other write leaves this marker older than the committed write and must
 * withhold stale faces until a fresh read lands (#6029/#6107).
 */
export function markRollSilentRefresh(client: QueryClient): void {
  const writtenAt = client.getQueryData<number>(queryKeys.roll.committedWriteAt()) ?? 0
  client.setQueryData(queryKeys.roll.silentRefreshAt(), writtenAt)
}

export function applyCommittedRollDie(client: QueryClient, die: number): void {
  markRollCommittedWrite(client)
  if (!DICE_LADDER.includes(die)) return
  client.setQueryData<DieStateResponse>(queryKeys.roll.dieState(), (current) =>
    current
      ? { ...current, die }
      : { die, ladder: [...DICE_LADDER], default_die: 6, last_roll: null },
  )
}

/**
 * Reconcile a committed Roll Again when both offer responses were lost.
 *
 * Bootstrap proves the pending series changed but does not carry the die. The
 * cached pre-write die is therefore advanced one rung locally only after that
 * proof; a later scoped read still confirms the authoritative value.
 */
export function applyRecoveredRollOffer(client: QueryClient): void {
  const current = client.getQueryData<DieStateResponse>(queryKeys.roll.dieState())
  markRollCommittedWrite(client)
  if (current == null || !DICE_LADDER.includes(current.die)) return
  const index = DICE_LADDER.indexOf(current.die)
  const die = DICE_LADDER[Math.min(index + 1, DICE_LADDER.length - 1)]
  client.setQueryData<DieStateResponse>(queryKeys.roll.dieState(), { ...current, die })
}

/**
 * Refresh the scoped Roll resources a committed snooze (Roll Again) changes.
 *
 * A committed snooze is the same native offer as Roll Again: it steps the
 * event-derived die, records the passed series in the browser cookie and moves
 * the pending pointer. The snooze hook publishes bootstrap itself, so only the
 * scoped die, eligible ids and visible cards refresh here. A failed refetch
 * rejects, so the caller reports the stale state with a refresh-only retry
 * instead of presenting it as fresh (#6029).
 */
export async function invalidateRollResourcesAfterSnooze(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true }, { throwOnError: true }),
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }, { throwOnError: true }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
  ])
}

/** Refresh scoped Roll + dependency reads after a blocked-roll prerequisite switch (#6496). */
export async function invalidateAfterRollPrerequisiteSwitch(client: QueryClient): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    client.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.lastRead() }),
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
  ])
}

/**
 * Refresh the minimal auth-resume set after a bfcache/visibility resume
 * recovery (`ResumeRecovery`, #2582). Scoped to the retained resume
 * resources — roll bootstrap and queue pages — so recovery reconciles data
 * without the unscoped `invalidateQueries()` blast that used to churn
 * deferred layout underneath an in-progress scroll restore.
 */
export async function invalidateAfterResumeRecovery(client: QueryClient): Promise<void> {
  await Promise.all([
    client.invalidateQueries({
      queryKey: queryKeys.roll.bootstrap(),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
    client.invalidateQueries({ queryKey: queryKeys.queue.activeCount(), exact: true }),
    client.resetQueries({ queryKey: queryKeys.completed.pages() }),
    client.resetQueries({ queryKey: queryKeys.excluded.pages() }),
    client.invalidateQueries({ queryKey: queryKeys.session.snapshotsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.activity.all }),
    // Reader Stats is derived from the same completed reads as History.
    client.invalidateQueries({ queryKey: queryKeys.readerStats.all }),
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
    // Open issue cards/thread views must not keep stale read/rating state
    // after resume recovery across tabs (#5264).
    client.invalidateQueries({ queryKey: queryKeys.issueCards.all }),
    client.invalidateQueries({ queryKey: queryKeys.thread.all }),
  ])
}

/**
 * Drop the cached roll bootstrap after a manual thread selection
 * (the retired manual thread-pick route, #2153) so the next Roll mount fetches the new
 * pending thread instead of replaying a still-fresh snapshot with no pending
 * selection (#2153). `resetQueries` (not `invalidateQueries`) is deliberate:
 * an invalidated-but-cached bootstrap would still be handed to Roll on mount
 * and briefly render the empty dice view before the refetch settles.
 */
export async function resetRollBootstrapAfterManualSelection(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.resetQueries({
      queryKey: queryKeys.roll.bootstrap(),
      exact: true,
    }),
    client.resetQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.resetQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
  ])
}

export async function invalidateAfterQueueMovement(client: QueryClient): Promise<void> {
  // The queue list reset, active-count, bootstrap, and excluded-view refreshes
  // are issued together so callers can await one settled pass.
  await Promise.all([
    // Reset (not invalidate) the paginated Queue loader: re-fetching already
    // loaded pages through their pre-mutation cursors can duplicate or skip
    // rows after ordering shifts (#933). Resetting drops every loaded page so
    // each active list re-requests exactly one bounded first page.
    client.resetQueries({ queryKey: queryKeys.queue.pages() }),
    client.invalidateQueries({
      queryKey: queryKeys.queue.activeCount(),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.bootstrap(),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.dieState(),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
    // Exclude/restore move a series across the active-queue boundary without
    // deleting it (#3807), so the excluded library view is a fourth surface
    // that changes membership. Reset it the same way the Queue list resets:
    // a cached page still lists a series on the wrong side of the boundary.
    client.resetQueries({ queryKey: queryKeys.excluded.pages() }),
    // Container-level bulk actions derive removable/restorable members from a
    // scoped excluded-member-status query; refresh it with the boundary change.
    client.invalidateQueries({ queryKey: queryKeys.excluded.memberStatusAll() }),
  ])
}

/**
 * Invalidate all Queue-affecting queries after a mutation that changes queue
 * ordering or membership (create, delete, reposition, shuffle, snooze,
 * unsnooze, reactivate, exclude, restore). TanStack Query refetches invalidated
 * queries automatically — callers must not also call `refetch()`.
 *
 * A create or delete also changes which existing editions the Add Series and
 * Edit/Rename forms should warn about (#3612), so the advisory duplicate
 * answers are refreshed in the same pass.
 */
export async function invalidateAfterQueueMutation(client: QueryClient): Promise<void> {
  await Promise.all([
    invalidateAfterQueueMovement(client),
    invalidatePotentialDuplicates(client),
  ])
}

/**
 * Refresh the advisory possible-existing-volume answers for Add/Edit (#3612).
 *
 * The checks live under one `queryKeys.thread.duplicateChecks()` prefix with the
 * app's 30s `staleTime`, so a form could otherwise keep serving an answer from
 * before a rename, create, or delete. For example, an empty result
 * cached just before the same title was created would hide the new duplicate.
 */
export async function invalidatePotentialDuplicates(
  client: QueryClient,
): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.thread.duplicateChecks() })
}

/**
 * Drop the cached "is this ComicVine volume imported?" answer for one volume
 * after an import (#3854).
 *
 * The add-series dialog reads that status to decide between "this will create a
 * new series" and "already in your queue". The queue-movement refresh above
 * deliberately touches only the retained Queue/Session resources, so a cached
 * `imported: false` would otherwise survive a successful import and let a
 * re-selection inside the query's `staleTime` window promise a brand-new series
 * for a series the user just added. Marking the key stale forces the next
 * confirm step to ask the server again.
 */
export async function invalidateComicVineImportStatus(
  client: QueryClient,
  volumeId: number,
): Promise<void> {
  await client.invalidateQueries({
    queryKey: queryKeys.comicVine.importStatus(volumeId),
    exact: true,
  })
}

/**
 * Refresh open views after a thread rename (#5264).
 *
 * Queue rows and thread detail/summary are patched in place by the caller, so
 * this only reconciles surfaces that render thread metadata from other caches:
 * Roll bootstrap/pool, the current session, reading plan/CBL views, and shared
 * issue-card batches so plan cards show renamed series titles. Queue order does
 * not change, so queue pages are not invalidated or reset here.
 */
export async function invalidateAfterThreadMetadataEdit(client: QueryClient): Promise<void> {
  await Promise.all([
    client.invalidateQueries({
      queryKey: queryKeys.roll.bootstrap(),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
    invalidateIssueCards(client),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
    // The thread page's "Next issue" line renders the series title from the
    // reading-boundary and blocking projections (#5486).
    client.invalidateQueries({ queryKey: queryKeys.dependencies.readingBoundariesAll() }),
    client.invalidateQueries({ queryKey: queryKeys.dependencies.blockingBatchAll() }),
  ])
}

/**
 * Refresh surfaces that show thread-level ComicVine mapping health after an
 * issue mapping confirm, replace, sibling mapping, or removal (#5264).
 *
 * Queue rows display "mapped N of M" counts from thread list data, and the
 * Roll manual picker reads mapping health from the bootstrap pool. Order does
 * not change, so queue pages are invalidated (not reset) to keep cursors
 * intact. Batched issue-card projections are refreshed so mapped badges and
 * confirmed covers stay current on every appearance.
 */
export async function invalidateAfterIssueMappingChange(client: QueryClient): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.bootstrap(),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
    invalidateIssueCards(client),
  ])
}

/**
 * Refresh every surface an undo (or session restore) rewrites (#3194).
 *
 * An undo restores queue order/membership, the current session, the roll
 * bootstrap, and the session-history aggregates that count reads and ratings,
 * so this composes the queue-movement refresh and adds the three undo-specific
 * spaces: the paginated Session history cards (whose "N issues read" total
 * must stop counting an undone rating), the snapshot lists the next undo reads
 * from, and the session detail page's snapshot list — the same rows the
 * History card counts, so both must refresh together (#3468).
 *
 * Session detail stays on its callers' explicit refetch because that is the
 * surface the caller already owns.
 *
 * TanStack Query refetches invalidated active queries — callers must not also
 * call `refetch()` for a key this helper already refreshes.
 */
export async function invalidateAfterUndo(client: QueryClient): Promise<void> {
  // The Last read strip renders the committed rate response from a cache-only
  // entry (#2720). Undo reverts that rating, so the entry is dropped rather
  // than left to show "Saved rating" for a rating that no longer exists (#6026).
  client.setQueryData(queryKeys.roll.lastRead(), null)
  await Promise.all([
    invalidateAfterQueueMovement(client),
    client.invalidateQueries({ queryKey: queryKeys.session.snapshotsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.undo.all }),
    // Undo restores read state, ratings, blockers, and history across views.
    client.invalidateQueries({ queryKey: queryKeys.activity.all }),
    client.invalidateQueries({ queryKey: queryKeys.readerStats.all }),
    client.invalidateQueries({ queryKey: queryKeys.thread.all }),
    client.invalidateQueries({ queryKey: queryKeys.issueCards.all }),
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
  ])
}

export async function invalidateReadingPlans(client: QueryClient): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.readingPlans.all })
  // Plan create/update/delete recompiles eligibility rules that Roll/Queue/session consume.
  await invalidateAfterQueueMovement(client)
}

/**
 * Refresh the plan surfaces after another tab committed a plan create,
 * update, or delete (#5686).
 *
 * Scoped to the plan queries this tab left stale: the writing tab already ran
 * the full eligibility refresh in its own mutation path, and a reader who is
 * only looking at the plans list must not pay Queue/Roll/session refetches for
 * a write it did not make.
 */
export async function invalidateReadingPlansAfterCrossTabChange(
  client: QueryClient,
): Promise<void> {
  // Invalidation alone can reuse a data-less initial request that started before
  // the remote commit. Cancel it first so every notice causes a fresh request.
  await client.cancelQueries({ queryKey: queryKeys.readingPlans.all })
  await client.invalidateQueries({ queryKey: queryKeys.readingPlans.all })
}

/**
 * Refresh Reading List surfaces after another tab renames or re-formats a
 * Thread (#5862).
 *
 * The editor seeds its draft from `customCBLs.detail` and the guide reader
 * renders `customCBLs.reader`. Issue rows additionally prefer the cached
 * batched IssueCard `thread_title` over the list entry's `series_name`
 * (`ComicIssueCard`, `ReadingListEntryCard`), so the card projection must be
 * refreshed too or the old title survives on every row even after the list
 * itself is current. Cancel in-flight reads first so a request that started
 * before the remote rename cannot be reused as fresh data.
 */
export async function invalidateReadingListsAfterCrossTabChange(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.cancelQueries({ queryKey: queryKeys.customCBLs.all }),
    client.cancelQueries({ queryKey: queryKeys.issueCards.all }),
  ])
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.all })
  await invalidateIssueCards(client)
}

/**
 * Refresh every surface a release-source follow or toggle rewrites.
 *
 * Both the create (follow) and enable/disable mutations invalidate the same
 * reader-view and release-source list prefixes, so they share this helper
 * instead of duplicating `invalidateQueries` calls in each hook.
 */
export async function invalidateReadingPlanReleaseSources(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({
      queryKey: queryKeys.readingPlans.reader(0).slice(0, 2),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.readingPlans.releaseSources(0).slice(0, 2),
    }),
  ])
}

export async function invalidateReadingPlanReader(
  client: QueryClient,
  planId: number,
): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.readingPlans.reader(planId) })
}

/**
 * Apply a committed reading plan to the cache and refresh dependent queries.
 * Centralizes the pattern used in useReadingPlans.ts useSaveReadingPlan and
 * CustomCBLBuilder.tsx apply mutation.
 */
export async function applyCommittedReadingPlan(
  client: QueryClient,
  plan: ContinuityPlan,
): Promise<void> {
  client.setQueryData(queryKeys.readingPlans.detail(plan.id), plan)
  // Other open tabs hold their own plan-list cache. Publish before awaiting
  // local refetches so a slow request cannot delay their reconciliation.
  notifyReadingPlansChanged()
  await client.invalidateQueries({
    queryKey: queryKeys.readingPlans.list(),
    exact: true,
  })
  await client.invalidateQueries({
    queryKey: queryKeys.readingPlans.reader(plan.id),
  })
  await invalidateAfterQueueMovement(client)
}

/**
 * Apply a successful source-linked CBL adoption to the cache (#4023).
 *
 * The commit writes the canonical Reading List and its entries in one
 * transaction; the compatibility plan projection is deliberately not treated
 * as the destination and is not seeded into the plan cache.
 */
export async function applyCommittedCblAdoption(
  client: QueryClient,
  listId: number,
): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.detail(listId) })
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true })
  await client.invalidateQueries({ queryKey: queryKeys.readingPlans.all })
  await invalidateAfterQueueMovement(client)
}

/**
 * Refresh every shared-definition surface without touching any Reading List
 * cache (#6291), e.g. after a removal whose participation list is unknown.
 */
export async function invalidateGlobalCblDefinitions(client: QueryClient): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all })
}

/**
 * Apply an adoption of a shared CBL definition to the cache (#6288/#6291).
 *
 * Adoption uses the shared definition without cloning it: the caller receives
 * exactly one participation Reading List. Refresh every surface that reads
 * adoption state (definition lists/details) plus the new participation list
 * and the surfaces derived from it.
 */
export async function applyAdoptedGlobalCblDefinition(
  client: QueryClient,
  adoption: GlobalCblAdoption,
): Promise<void> {
  const listId = adoption.custom_cbl_list_id
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.detail(listId) }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.reader(listId) }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    invalidateAfterQueueMovement(client),
  ])
}

/**
 * Apply the removal of one's own adoption of a shared definition (#6288/#6291).
 *
 * The removal is scoped to the current reader: the shared definition, its
 * entries, and every other reader's participation are untouched. Only the
 * caller's participation list disappears, so its caches are removed while the
 * definition caches are merely invalidated (they still exist server-side).
 */
export async function applyRemovedGlobalCblAdoption(
  client: QueryClient,
  definitionId: number,
  listId: number,
): Promise<void> {
  client.removeQueries({ queryKey: queryKeys.customCBLs.detail(listId), exact: true })
  client.removeQueries({ queryKey: queryKeys.customCBLs.reader(listId), exact: true })
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    invalidateReadingEligibility(client, { includeAuthoringLists: true }),
  ])
}

/**
 * Apply a trusted shared-definition edit to the cache (#6288/#6291).
 *
 * The edit propagates into every adopter's participation, so the definition
 * detail is seeded and every definition list page is patched in place, then
 * the whole definition prefix and every Reading List surface are invalidated
 * (not removed): each reader's authored view refetches while personal UI
 * state (skips, overlap choices, reading history, in-progress drafts keyed by
 * list identity) is preserved.
 */
export async function applyGlobalCblDefinitionEdit(
  client: QueryClient,
  result: GlobalCblDefinitionEdit,
): Promise<void> {
  const definition = result.definition
  client.setQueryData(queryKeys.globalCblDefinitions.detail(definition.id), definition)
  for (const [key, page] of client.getQueriesData<GlobalCblDefinitionList>({
    queryKey: queryKeys.globalCblDefinitions.lists(),
  })) {
    if (!page || !Array.isArray(page.definitions)) continue
    const index = page.definitions.findIndex((summary) => summary.id === definition.id)
    if (index === -1) continue
    const next: GlobalCblDefinitionList = {
      ...page,
      definitions: page.definitions.map((summary) =>
        summary.id === definition.id
          ? {
              ...summary,
              definition_key: definition.definition_key,
              name: definition.name,
              description: definition.description ?? null,
              mode: definition.mode,
              authority_user_id: definition.authority_user_id,
              is_authority: definition.is_authority,
              authority_custom_cbl_list_id: definition.authority_custom_cbl_list_id ?? null,
              source_cbl_source_list_id: definition.source_cbl_source_list_id ?? null,
              source_revision_sha: definition.source_revision_sha ?? null,
              source_content_hash: definition.source_content_hash ?? null,
              revision: definition.revision,
              created_at: definition.created_at,
              updated_at: definition.updated_at,
              entry_count: definition.entry_count,
              adopter_count: definition.adopter_count,
            }
          : summary,
      ),
    }
    client.setQueryData(key, next)
  }
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all }),
    // Authored view for every adopter of this definition: refetch in place so
    // personal skips, overlap choices and reading history are never discarded.
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    invalidateReadingEligibility(client, { includeAuthoringLists: true }),
  ])
}

/**
 * @deprecated Use `applyCommittedReadingPlan` instead.
 */
export async function applyCommittedReadingPlanUpdate(
  client: QueryClient,
  plan: ContinuityPlan,
): Promise<void> {
  return applyCommittedReadingPlan(client, plan)
}

/**
 * Invalidate only the `comicVine.issueIntelligence(issueId)` cache bucket after
 * a ComicVine identity correction/replacement so the rating view refetches the
 * freshly confirmed issue metadata without clearing unrelated caches.
 */
export async function invalidateComicVineIssueIntelligence(
  client: QueryClient,
  issueId: number,
): Promise<void> {
  await client.invalidateQueries({
    queryKey: queryKeys.comicVine.issueIntelligence(issueId),
    exact: true,
  })
}

/**
 * Drop provider details for an issue whose mapping was removed, then refetch.
 * Clearing first prevents stale cover/creator data from surviving a failed
 * post-removal refresh.
 */
export async function clearComicVineIssueIntelligence(
  client: QueryClient,
  issueId: number,
): Promise<void> {
  const filter = { queryKey: queryKeys.comicVine.issueIntelligence(issueId), exact: true }
  // Active queries are not removed by removeQueries. Cancel the old identity's
  // request before clearing its data, then refetch the same owned-issue key so
  // a late response cannot restore stale cover or creator credits (#5695).
  await client.cancelQueries(filter)
  client.setQueryData(filter.queryKey, null)
  await client.invalidateQueries(filter)
}

/**
 * Invalidate the `comicVine.issueIntelligence(issueId)` cache bucket for every
 * issue a series-mapping commit confirmed. The sibling mapping offer confirms
 * several issues in one request, so each confirmed issue needs its own bucket
 * invalidated without clearing unrelated caches.
 */
export async function invalidateComicVineIssueIntelligenceMany(
  client: QueryClient,
  issueIds: readonly number[],
): Promise<void> {
  await Promise.all(issueIds.map((issueId) => invalidateComicVineIssueIntelligence(client, issueId)))
}

/**
 * Drop identity-bound provider details before refetching every issue a series
 * mapping commit confirmed. Keeping a previous identity's cached creators or
 * cover visible during the refetch would show the wrong data for an unchanged
 * canonical Issue (#5695).
 */
export async function clearComicVineIssueIntelligenceMany(
  client: QueryClient,
  issueIds: readonly number[],
): Promise<void> {
  await Promise.all(issueIds.map((issueId) => clearComicVineIssueIntelligence(client, issueId)))
}

/**
 * Reconcile the projections an exact ComicVine hydration rewrites: batched
 * issue cards (confirmed cover) and the per-thread creator-credit columns.
 *
 * The scoped `comicVine.issueIntelligence(issueId)` read is refetched directly
 * by the hydration owner, so it is deliberately absent here; invalidating it
 * again would send a second GET for the same just-hydrated issue. This helper
 * runs only for a deliberate exact-issue open or explicit Retry, never from a
 * list/queue/series row, so it cannot fan out provider requests.
 */
export async function invalidateComicVineHydrationProjections(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    invalidateIssueCards(client),
    client.invalidateQueries({ queryKey: queryKeys.thread.all }),
  ])
}

/**
 * Invalidate the `comicVine.issueIdentity(issueId)` cache bucket after an
 * identity confirm/replace/remove so every card for the same canonical Issue
 * re-reads the new mapping state without a full-page refresh.
 */
export async function invalidateComicVineIssueIdentity(
  client: QueryClient,
  issueId: number,
): Promise<void> {
  await client.invalidateQueries({
    queryKey: queryKeys.comicVine.issueIdentity(issueId),
    exact: true,
  })
}

/**
 * Update the cached `image_url` for an issue's ComicVine intelligence in-place
 * so the newly selected cover renders immediately after a correction. The
 * subsequent invalidation/refetch confirms the optimistic value from the server.
 */
export function applyComicVineCorrectionOptimistically(
  client: QueryClient,
  issueId: number,
  imageUrl: string | null,
): void {
  if (imageUrl === undefined) return
  client.setQueryData(queryKeys.comicVine.issueIntelligence(issueId), (old: unknown) => {
    if (!old || !isObject(old)) {
      // SAFETY: non-object cache values are intentionally discarded unchanged; the never widen preserves the cache value type.
      return old as never
    }
    // SAFETY: isObject(old) above narrows the cache value to a record shape that supports the 'in' probe.
    const record = old as Record<string, string | null>
    if (!('image_url' in record)) {
      // SAFETY: the 'in' check above confirms the record already has the image_url key before reading it.
      return old as never
    }
    // SAFETY: isObject(old) and the 'in' probe guarantee the spread source is an assignable object.
    return { ...(old as object), image_url: imageUrl } as never
  })
}

/**
 * Update a single thread's metadata in every loaded Queue infinite-query page
 * in-place. Use this for mutations that change thread metadata (title, notes,
 * issues_remaining, rating) without changing queue ordering or membership.
 *
 * Returns immediately — no network refetch is triggered for the Queue list.
 */
export function applyEditedThreadToQueuePages(
  client: QueryClient,
  updatedThread: Thread,
): void {
  const patchLoadedPages = (old: InfiniteData<ThreadListResponse> | undefined) => {
    if (!old) return old
    return {
      ...old,
      pages: old.pages.map((page) => ({
        ...page,
        threads: page.threads.map((t) =>
          t.id === updatedThread.id ? { ...t, ...updatedThread } : t,
        ),
      })),
    }
  }

  client.setQueriesData<InfiniteData<ThreadListResponse>>(
    { queryKey: queryKeys.queue.pages() },
    patchLoadedPages,
  )
  // Finished Series has a separate cursor/cache from the active Queue.
  // Renames must update already-loaded completed rows too.
  client.setQueriesData<InfiniteData<ThreadListResponse>>(
    { queryKey: queryKeys.completed.pages() },
    patchLoadedPages,
  )

  client.setQueryData(queryKeys.thread.detail(updatedThread.id), updatedThread)
  client.setQueryData(queryKeys.thread.summary(updatedThread.id), updatedThread)
}

/**
 * Refresh creator analytics after a series' manual creator credits change so
 * add/edit/remove shows up on the Creators pages without a full page reload
 * (#3461). The creator browse list, detail, summaries, comparison, team
 * chemistry, and metric drilldowns are all server-derived from those credits,
 * so every `creators`/`creator` query prefix is invalidated.
 */
export async function invalidateAfterCreatorCreditChange(client: QueryClient): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.creators.all }),
    client.invalidateQueries({ queryKey: queryKeys.creator.all }),
  ])
}

/**
 * Boolean guard for the paged (infinite) issue cache shape. The
 * `queryKeys.thread.issuePages` prefix also hosts the flattened all-issues
 * array (`queryKeys.thread.issuePagesAll`), so shape-matching updaters must
 * skip array-valued queries instead of treating them as `{ pages }` data.
 */
function isIssuePagesInfiniteData(data: unknown): data is InfiniteData<IssueListResponse> {
  return (
    isObject(data)
    && Array.isArray(data.pages)
    && data.pages.every((page) => isObject(page) && Array.isArray(page.issues))
  )
}

/**
 * Apply an authoritative issue read-status result to the cache so the thread
 * detail view reflects a toggle without refetching every loaded issue page.
 *
 * The snapshot carries the reconciled visible issues plus the server-refreshed
 * thread; the issues are patched in-place across every loaded infinite page
 * (keyed via `queryKeys.thread.issuePages`) and the thread is pushed through
 * `applyEditedThreadToQueuePages` (detail, summary, and queue rows).
 */
export function applyIssueReadSnapshotToCache(
  client: QueryClient,
  snapshot: IssueMutationSnapshot,
): void {
  const { issues: snapshotIssues, thread: updatedThread } = snapshot
  const issuesById = new Map(snapshotIssues.map((issue) => [issue.id, issue]))

  client.setQueriesData<InfiniteData<IssueListResponse>>(
    {
      queryKey: queryKeys.thread.issuePages(updatedThread.id),
      predicate: (query) => isIssuePagesInfiniteData(query.state.data),
    },
    (old) => {
      if (!old) return old
      return {
        ...old,
        pages: old.pages.map((page) => ({
          ...page,
          issues: page.issues.map((issue: Issue) => issuesById.get(issue.id) ?? issue),
        })),
      }
    },
  )

  applyEditedThreadToQueuePages(client, updatedThread)
  void invalidateAfterReaderProgress(client)
}

/**
 * Refresh the retained data a DependencyBuilder change can affect: the thread
 * detail/summary, dependency and crossover groups, reading orders, current
 * session, and queue pages. Replaces the previous one-off thread refetch in the
 * thread detail view.
 */
export async function invalidateAfterDependencyChange(
  client: QueryClient,
  threadId: number,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    client.invalidateQueries({ queryKey: queryKeys.crossover.all }),
    client.invalidateQueries({ queryKey: queryKeys.thread.detail(threadId), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.thread.summary(threadId), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.readingOrders.forThread(threadId) }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
    client.invalidateQueries({ queryKey: queryKeys.roll.all }),
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
  ])
}

/**
 * Apply a created custom CBL to the cache and refresh the list view.
 * Mirrors the pattern used in CustomCBLBuilder.tsx create mutation.
 */
export async function applyCreatedCustomCBL(
  client: QueryClient,
  created: CustomCBL,
): Promise<void> {
  client.setQueryData(queryKeys.customCBLs.detail(created.id), created)
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true })
  await invalidateReadingEligibility(client)
}

/**
 * Apply an updated custom CBL to the cache and refresh the list view.
 * Mirrors the pattern used in CustomCBLBuilder.tsx save mutation.
 */
export async function applyUpdatedCustomCBL(
  client: QueryClient,
  saved: CustomCBL,
): Promise<void> {
  client.setQueryData(queryKeys.customCBLs.detail(saved.id), saved)
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true })
  await client.invalidateQueries({
    queryKey: queryKeys.cblSources.readingListCandidates(saved.id),
    exact: true,
  })
  await invalidateReadingEligibility(client)
}

/** Cache (or clear with an explicit null) one exact list's replacement Undo token. */
export function setReplacementUndoSnapshot(client: QueryClient, listId: number, snapshot: ReplacementUndoSnapshot | null): void {
  const key = queryKeys.customCBLs.replacementUndo(listId)
  client.setQueryData(key, snapshot)
  if (snapshot === null) {
    // Revalidate so mounted hooks converge on the server's cleared state.
    void client.invalidateQueries({ queryKey: key, exact: true })
  }
}

/**
 * Remove a custom CBL from the cache and refresh the list view.
 * Mirrors the pattern used in CustomCBLBuilder.tsx delete mutation.
 */
export async function applyDeletedCustomCBL(
  client: QueryClient,
  deletedId: number,
): Promise<void> {
  client.removeQueries({ queryKey: queryKeys.customCBLs.detail(deletedId), exact: true })
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true })
  await invalidateReadingEligibility(client)
}

/**
 * Invalidate all queries affected by session recovery in ResumeRecovery.
 * Replaces the blanket `invalidateQueries()` call with targeted invalidation.
 */
export async function invalidateSessionRecoveryCache(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.bootstrap(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
  ])
}

export type IssueCacheRollback = () => void

/**
 * Optimistically update an issue's status in the cache.
 * Used by useToggleIssueStatus mutation.
 */
export function optimisticallyUpdateIssueStatus(
  client: QueryClient,
  threadId: number,
  issue: Issue,
  nextStatus: 'read' | 'unread',
): IssueCacheRollback {
  const allIssuesKey = queryKeys.thread.issuePagesAll(threadId)
  const previousIssues = client.getQueryData<Issue[]>(allIssuesKey)

  if (previousIssues) {
    const updatedIssue: Issue = {
      ...issue,
      status: nextStatus,
      read_at: nextStatus === 'read' ? new Date().toISOString() : null,
    }
    client.setQueryData<Issue[]>(
      allIssuesKey,
      previousIssues.map((i) => (i.id === issue.id ? updatedIssue : i)),
    )
  }

  return () => {
    if (previousIssues) {
      client.setQueryData(allIssuesKey, previousIssues)
    }
  }
}

/**
 * Optimistically delete an issue from the cache.
 * Used by useDeleteIssue mutation.
 */
export function optimisticallyDeleteIssue(
  client: QueryClient,
  threadId: number,
  issueId: number,
): IssueCacheRollback {
  const allIssuesKey = queryKeys.thread.issuePagesAll(threadId)
  const previousIssues = client.getQueryData<Issue[]>(allIssuesKey)

  if (previousIssues) {
    client.setQueryData<Issue[]>(
      allIssuesKey,
      previousIssues.filter((i) => i.id !== issueId),
    )
  }

  return () => {
    if (previousIssues) {
      client.setQueryData(allIssuesKey, previousIssues)
    }
  }
}

/**
 * Optimistically reorder issues in the cache.
 * Used by useReorderIssues mutation.
 */
export function optimisticallyReorderIssues(
  client: QueryClient,
  threadId: number,
  issueIds: number[],
): IssueCacheRollback {
  const allIssuesKey = queryKeys.thread.issuePagesAll(threadId)
  const previousIssues = client.getQueryData<Issue[]>(allIssuesKey)

  if (previousIssues) {
    const issueMap = new Map(previousIssues.map((i) => [i.id, i]))
    const reordered = issueIds.flatMap((id) => {
      const issue = issueMap.get(id)
      return issue ? [issue] : []
    })
    client.setQueryData<Issue[]>(allIssuesKey, reordered)
  }

  return () => {
    if (previousIssues) {
      client.setQueryData(allIssuesKey, previousIssues)
    }
  }
}

/**
 * Invalidate crossover group caches after a mutation that changes group
 * membership or metadata (create, rename, delete, addMember, addIssueRange,
 * removeMember). The list query is invalidated so the CrossoversPage refetches
 * the full group list with updated membership counts.
 */
export async function invalidateAfterCrossoverMutation(
  client: QueryClient,
): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.crossover.all })
}

/**
 * Refresh the batched crossover-membership lookup for a specific thread set.
 * Used to retry a failed overlap check without invalidating unrelated caches.
 */
export async function invalidateCrossoverGroupsForThreads(
  client: QueryClient,
  threadIds: number[],
): Promise<void> {
  if (threadIds.length === 0) return
  await client.invalidateQueries({
    queryKey: queryKeys.crossover.groups(threadIds),
  })
}

/**
 * Apply a migrated thread to the cache and invalidate thread list.
 * Used after a thread is migrated to issue tracking.
 */
export async function applyMigratedThreadCache(
  client: QueryClient,
  thread: Thread,
): Promise<void> {
  client.setQueryData(queryKeys.thread.detail(thread.id), thread)
  client.setQueryData(queryKeys.thread.summary(thread.id), thread)
  await client.invalidateQueries({ queryKey: queryKeys.thread.list() })
}

/**
 * Refresh the resources that carry the die after a die command
 * (`POST /v2/roll/dice-command` or `POST /v2/roll/reset`).
 *
 * The die is server truth, and both the roll bootstrap and the current session
 * report it. Without this invalidation the cached bootstrap keeps the
 * pre-command value for the rest of the Roll session, so the header can keep
 * showing the die the reader just replaced.
 */
export async function invalidateAfterRollDieModeUpdate(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({
      queryKey: queryKeys.roll.bootstrap(),
      exact: true,
    }),
    // The Roll header now reads its selected die from the scoped resource, so a
    // die command must refresh that query too or the header keeps showing the
    // die the reader just replaced until the query's stale window elapses.
    client.invalidateQueries({
      queryKey: queryKeys.roll.dieState(),
      exact: true,
    }),
    // The scoped pool is bounded by the current die, so a die command can
    // change it without changing the snooze list.
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
  ])
}

/**
 * Mark the roll bootstrap query stale when navigating away from Roll
 * (e.g., Roll -> Queue). This avoids an eager HTTP request on navigation
 * while preserving the #3761 pending-roll correctness guarantee: the query
 * will refetch on the next active use (returning to Roll) instead of
 * replaying a stale snapshot with `pending_thread_id: null`.
 */
export async function invalidateRollBootstrapOnNavigation(
  client: QueryClient,
): Promise<void> {
  await client.invalidateQueries({
    queryKey: queryKeys.roll.bootstrap(),
    exact: true,
    refetchType: 'none',
  })
}

/**
 * Refresh the roll bootstrap so active Roll views refetch authoritative state
 * (used after direct issue corrections that bypass cache-effect helpers).
 */
export async function invalidateRollBootstrap(client: QueryClient): Promise<void> {
  await client.invalidateQueries({
    queryKey: queryKeys.roll.bootstrap(),
    exact: true,
  })
}

/**
 * Refresh every surface a tag mutation rewrites (issue #3032).
 *
 * Tag creates/updates/deletes and (bulk) assignment changes rewrite the tag
 * list, usage counts, and the effective tags of every touched target. The
 * Roll screen renders the rolled issue's effective tags inline, so the roll
 * bootstrap joins the refresh; the bootstrap refetch is what re-renders Roll
 * without navigating away. Other entity caches (queue pages, thread detail)
 * do not embed tags and stay untouched.
 *
 * TanStack Query refetches invalidated active queries — callers must not also
 * call `refetch()` for a key this helper already refreshes.
 */
export async function invalidateAfterTagMutation(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.tags.all }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.bootstrap(),
      exact: true,
    }),
  ])
}

interface ReadingEligibilityInvalidationOptions {
  includeAuthoringLists?: boolean
  /**
   * When false, mark the Roll bootstrap stale without refetching active
   * observers. Use when the caller will fetch and publish the authoritative
   * bootstrap itself (e.g. Roll rating flow) to avoid duplicate requests.
   */
  refetchRollBootstrap?: boolean
  /**
   * Reset the paginated Queue instead of invalidating it. Rating can reorder
   * the Queue, and refetching loaded pages through their pre-mutation cursors
   * can duplicate or skip rows (#933). Read/progress flows that do not reorder
   * keep the default invalidation.
   */
  resetQueue?: boolean
}

/** A global read can release requirements in other series and overlapping lists. */
async function invalidateReadingEligibility(
  client: QueryClient,
  options: ReadingEligibilityInvalidationOptions = {},
): Promise<void> {
  const {
    includeAuthoringLists = false,
    refetchRollBootstrap = true,
    resetQueue = false,
  } = options
  // An initial request with no cached data is not restarted by invalidateQueries.
  // It may have started before the committed read and return stale blockers or
  // progress. Cancel those requests before refetching the same projections.
  const refreshPrefixes = [
    queryKeys.thread.all,
    queryKeys.issueCards.all,
    queryKeys.queue.all,
    queryKeys.completed.pages(),
    queryKeys.roll.eligibleIssueIdsAll(),
    queryKeys.roll.issueCardsAll(),
    queryKeys.roll.dieState(),
    queryKeys.roll.lastRead(),
    ...(refetchRollBootstrap ? [queryKeys.roll.bootstrap()] : []),
    queryKeys.dependencies.all,
    queryKeys.readerContext.all,
    queryKeys.readingPlans.all,
    includeAuthoringLists ? queryKeys.customCBLs.all : queryKeys.customCBLs.readers(),
    queryKeys.session.all,
    queryKeys.activity.all,
  ]
  await client.cancelQueries({
    predicate: (query) =>
      query.isActive() &&
      query.state.data === undefined &&
      query.state.fetchStatus === 'fetching' &&
      refreshPrefixes.some((prefix) =>
        prefix.every((part, index) => query.queryKey[index] === part),
      ),
  })
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.thread.all }),
    // Legacy read/unread and direct v2 writes change the shared card status too.
    client.invalidateQueries({ queryKey: queryKeys.issueCards.all }),
    // Rating reorders the Queue; resetting drops loaded pages so they are not
    // refetched through stale cursors (#933). Other read/progress mutations
    // keep plain invalidation and its isInvalidated semantics.
    resetQueue
      ? client.resetQueries({ queryKey: queryKeys.queue.all })
      : client.invalidateQueries({ queryKey: queryKeys.queue.all }),
    // Direct reads/issue edits can move a series into Finished Series while the
    // shelf stays mounted; invalidate active observers without clearing data.
    // Rating keeps its own conditional reset when it marks a series completed.
    client.invalidateQueries({ queryKey: queryKeys.completed.pages() }),
    // Keep other Roll surfaces actively refreshed; bootstrap may be owned by an
    // explicit authoritative fetch in some rating flows.
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.roll.lastRead(), exact: true }),
    client.invalidateQueries(
      refetchRollBootstrap
        ? { queryKey: queryKeys.roll.bootstrap(), exact: true }
        : { queryKey: queryKeys.roll.bootstrap(), exact: true, refetchType: 'none' },
    ),
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    // Reader context includes neighboring issues' statuses and rating counts.
    client.invalidateQueries({ queryKey: queryKeys.readerContext.all }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    client.invalidateQueries({ queryKey: includeAuthoringLists ? queryKeys.customCBLs.all : queryKeys.customCBLs.readers() }),
    client.invalidateQueries({ queryKey: queryKeys.session.all }),
    // Reading/rating actions emit logical history entries surfaced by the
    // owner-scoped Activity (History) view.
    client.invalidateQueries({ queryKey: queryKeys.activity.all }),
    // Reader Stats is derived from the same completed reads (#5694).
    client.invalidateQueries({ queryKey: queryKeys.readerStats.all }),
  ])
}

/** Refresh global read state without refetching a just-saved authoring draft. */
export async function invalidateAfterReaderProgress(
  client: QueryClient,
  options: { refetchRollBootstrap?: boolean; resetQueue?: boolean } = {},
): Promise<void> {
  await invalidateReadingEligibility(client, {
    includeAuthoringLists: true,
    refetchRollBootstrap: options.refetchRollBootstrap,
    resetQueue: options.resetQueue,
  })
}

/**
 * Refresh every batched issue-card projection after the mapping state of one
 * issue changes, so the confirmed mapping, provider CDN cover and mapped
 * badge re-render on every appearance of the same canonical issue without a
 * full-page reload (#4444/#4450).
 */
export async function invalidateIssueCards(client: QueryClient): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.issueCards.all })
}

/** Replace one card in every cached issue-card list that already holds it. */
function replaceCachedCard(client: QueryClient, updated: IssueCard): void {
  for (const [key, value] of client.getQueriesData<IssueCard[]>({ queryKey: queryKeys.issueCards.all })) {
    if (!Array.isArray(value)) continue
    const index = value.findIndex((card) => card.issue_id === updated.issue_id)
    if (index === -1) continue
    const next = value.slice()
    next[index] = updated
    client.setQueryData(key, next)
  }
}

/**
 * Reconcile every cache a direct issue read/rate touches (#4444).
 * The confirmed card replaces the stale card in place, so duplicated
 * appearances of the same issue agree immediately; thread progress is
 * merged into the detail/summary caches without clobbering unrelated
 * thread metadata; then the shared eligibility invalidation refreshes
 * Thread, CBL/List/Plan, Queue, Roll and History reads.
 */
export async function applyIssueCardMutation(
  client: QueryClient,
  response: IssueReadRateResponse,
): Promise<void> {
  replaceCachedCard(client, response.issue)
  const progress = response.thread
  const mergeProgress = (cached: Thread | undefined): Thread | undefined => {
    if (!cached) return undefined
    // SAFETY: the native direct-read response always returns a valid Thread status string.
    return {
      ...cached,
      issues_remaining: progress.issues_remaining,
      status: progress.status as Thread['status'],
      last_rating: progress.last_rating !== undefined ? progress.last_rating : cached.last_rating ?? null,
      reading_progress: progress.reading_progress !== undefined ? progress.reading_progress : cached.reading_progress ?? null,
      next_unread_issue_id: progress.next_unread_issue_id ?? null,
    }
  }
  const cachedDetail = client.getQueryData<Thread>(queryKeys.thread.detail(progress.thread_id))
  if (cachedDetail) {
    client.setQueryData<Thread>(queryKeys.thread.detail(progress.thread_id), mergeProgress(cachedDetail))
  }
  const cachedSummary = client.getQueryData<Thread>(queryKeys.thread.summary(progress.thread_id))
  if (cachedSummary) {
    client.setQueryData<Thread>(queryKeys.thread.summary(progress.thread_id), mergeProgress(cachedSummary))
  }
  await Promise.all([
    invalidateAfterReaderProgress(client),
    // Crossover detail rows and CBL adoption previews render the read label,
    // progress and Next Up from their own parent queries, which none of the
    // reader-progress prefixes above cover. Refresh them so a direct read on
    // one of the new #4445 controls cannot leave those rows stale (#4445).
    // Invalidating a preview refetches its server projection but leaves the
    // reader's local checklist decisions untouched (same content_hash).
    client.invalidateQueries({ queryKey: queryKeys.crossover.all }),
    client.invalidateQueries({ queryKey: queryKeys.cblSources.previewAll() }),
    // Creator ratings, averages, comparison breakdowns and issue evidence are
    // derived from saved ratings; keep them coherent with the shared card.
    client.invalidateQueries({ queryKey: queryKeys.creator.all }),
    client.invalidateQueries({ queryKey: queryKeys.creators.all }),
  ])
}

/** Refresh every surface whose eligibility changed after an owner repair. */
export async function invalidateAfterReadingGraphRepair(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.readingGraph.all }),
    invalidateReadingEligibility(client, { includeAuthoringLists: true }),
  ])
}
