import { refreshIssueAffinity } from './affinityCacheEffects'
import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Reading-progress cache effects (#7422). Moved out of the central
 * cacheEffects.ts so eligibility and reader-progress changes edit only this
 * file; behaviour, keys and invalidation scope are unchanged.
 */

interface ReadingEligibilityInvalidationOptions {
  includeAuthoringLists?: boolean
  /**
   * Reset the paginated Queue instead of invalidating it. Rating can reorder
   * the Queue, and refetching loaded pages through their pre-mutation cursors
   * can duplicate or skip rows (#933). Read/progress flows that do not reorder
   * keep the default invalidation.
   */
  resetQueue?: boolean
  /**
   * Reset only the paginated Queue loader while the whole-queue count keeps
   * its settled data and refetches in the background. Used when a write can
   * reorder loaded pages but must not blank a mounted count. `resetQueue`
   * takes precedence.
   */
  resetQueuePages?: boolean
}

/**
 * Reconcile the Queue after a reader-progress write.
 *
 * A write that can reorder the Queue resets the loader instead of refetching
 * its loaded pages through pre-mutation cursors (#933). `resetQueue` drops
 * every Queue query; `resetQueuePages` drops only the paginated loader so a
 * mounted whole-queue count keeps its settled data.
 */
async function refreshQueueAfterProgress(
  client: QueryClient,
  { resetQueue, resetQueuePages }: { resetQueue: boolean; resetQueuePages: boolean },
): Promise<void> {
  if (resetQueue) {
    await client.resetQueries({ queryKey: queryKeys.queue.all })
    return
  }
  if (resetQueuePages) {
    await Promise.all([
      client.resetQueries({ queryKey: queryKeys.queue.pages() }),
      client.invalidateQueries({ queryKey: queryKeys.queue.activeCount(), exact: true }),
    ])
    return
  }
  await client.invalidateQueries({ queryKey: queryKeys.queue.all })
}

/** A global read can release requirements in other series and overlapping lists. */
export async function invalidateReadingEligibility(
  client: QueryClient,
  options: ReadingEligibilityInvalidationOptions = {},
): Promise<void> {
  const { includeAuthoringLists = false, resetQueue = false, resetQueuePages = false } = options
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
    queryKeys.dependencies.all,
    queryKeys.readerContext.all,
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
  // Affinity estimates refit on the reader's changed rating history (#7023);
  // refresh them without holding up this invalidation pass.
  void refreshIssueAffinity(client)
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.thread.all }),
    // Legacy read/unread and direct v2 writes change the shared card status too.
    client.invalidateQueries({ queryKey: queryKeys.issueCards.all }),
    // Rating reorders the Queue; resetting drops loaded pages so they are not
    // refetched through stale cursors (#933). Other read/progress mutations
    // keep plain invalidation and its isInvalidated semantics.
    refreshQueueAfterProgress(client, { resetQueue, resetQueuePages }),
    // Direct reads/issue edits can move a series into Finished Series while the
    // shelf stays mounted; invalidate active observers without clearing data.
    // Rating keeps its own conditional reset when it marks a series completed.
    client.invalidateQueries({ queryKey: queryKeys.completed.pages() }),
    // Keep every Roll surface actively refreshed after the write.
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.roll.lastRead(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    // Reader context includes neighboring issues' statuses and rating counts.
    client.invalidateQueries({ queryKey: queryKeys.readerContext.all }),
    client.invalidateQueries({ queryKey: includeAuthoringLists ? queryKeys.customCBLs.all : queryKeys.customCBLs.readers() }),
    client.invalidateQueries({ queryKey: queryKeys.session.all }),
    // Reading/rating actions emit logical history entries surfaced by the
    // owner-scoped Activity (History) view.
    client.invalidateQueries({ queryKey: queryKeys.activity.all }),
    // Reader Stats is derived from the same completed reads (#5694).
    client.invalidateQueries({ queryKey: queryKeys.readerStats.all }),
  ])
}

export async function invalidateAfterReaderProgress(
  client: QueryClient,
  options: { resetQueue?: boolean; resetQueuePages?: boolean } = {},
): Promise<void> {
  await invalidateReadingEligibility(client, {
    includeAuthoringLists: true,
    resetQueue: options.resetQueue,
    resetQueuePages: options.resetQueuePages,
  })
}
