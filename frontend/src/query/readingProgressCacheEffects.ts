import { refreshIssueAffinity } from './affinityCacheEffects'
import { hashKey, type InfiniteData, type Query, type QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Reading-progress cache effects (#7422). Moved out of the central
 * cacheEffects.ts so eligibility and reader-progress changes edit only this
 * file; behaviour, keys and invalidation scope are unchanged.
 */

interface ReadingEligibilityInvalidationOptions {
  includeAuthoringLists?: boolean
  /** A Reading List that was just deleted: its reader must not be fetched again. */
  deletedListId?: number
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
  /**
   * Projections already written from the mutation response (#7512). Their
   * invalidations are skipped so a complete response issues no follow-up GETs.
   */
  hydrated?: {
    issueCards?: boolean
    dieState?: boolean
    lastRead?: boolean
    eligibleIssueIds?: boolean
  }
}

/**
 * Reconcile the Queue after a reader-progress write.
 *
 * A write that can reorder the Queue must not refetch loaded pages through
 * pre-mutation cursors (#933). `resetQueue` drops every Queue query;
 * `resetQueuePages` restarts only the paginated loader so a mounted
 * whole-queue count keeps its settled data.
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
      restartQueuePages(client),
      client.invalidateQueries({ queryKey: queryKeys.queue.activeCount(), exact: true }),
    ])
    return
  }
  await client.invalidateQueries({ queryKey: queryKeys.queue.all })
}

/**
 * Restart paging from page one without blanking the rows on screen. Later pages
 * carry pre-mutation cursors, so they are dropped before the refetch. Page one
 * stays rendered until the fresh one lands, which keeps an open Queue drawer
 * mounted on the comic that was just rated.
 */
async function restartQueuePages(client: QueryClient): Promise<void> {
  const queryKey = queryKeys.queue.pages()
  // Cancel first: a cancelled page fetch reverts to the data it started from.
  await client.cancelQueries({ queryKey })
  client.setQueriesData<InfiniteData<unknown>>({ queryKey }, (data) =>
    data && { pages: data.pages.slice(0, 1), pageParams: data.pageParams.slice(0, 1) })
  await client.invalidateQueries({ queryKey })
}

/** Keeps the reader of a deleted Reading List out of a refetch. */
function exceptDeletedReader(deletedListId: number | undefined) {
  if (deletedListId === undefined) return {}
  const deleted = hashKey(queryKeys.customCBLs.reader(deletedListId))
  return { predicate: (query: Query) => hashKey(query.queryKey) !== deleted }
}

/** A global read can release requirements in other series and overlapping lists. */
export async function invalidateReadingEligibility(
  client: QueryClient,
  options: ReadingEligibilityInvalidationOptions = {},
): Promise<void> {
  const {
    includeAuthoringLists = false,
    deletedListId,
    resetQueue = false,
    resetQueuePages = false,
    hydrated = {},
  } = options
  // An initial request with no cached data is not restarted by invalidateQueries.
  // It may have started before the committed read and return stale blockers or
  // progress. Cancel those requests before refetching the same projections.
  const refreshPrefixes = [
    queryKeys.thread.all,
    ...(hydrated.issueCards ? [] : [queryKeys.issueCards.all]),
    queryKeys.queue.all,
    queryKeys.completed.pages(),
    ...(hydrated.eligibleIssueIds ? [] : [queryKeys.roll.eligibleIssueIdsAll()]),
    ...(hydrated.issueCards ? [] : [queryKeys.roll.issueCardsAll()]),
    ...(hydrated.dieState ? [] : [queryKeys.roll.dieState()]),
    ...(hydrated.lastRead ? [] : [queryKeys.roll.lastRead()]),
    queryKeys.dependencies.all,
    queryKeys.readerContext.all,
    includeAuthoringLists ? queryKeys.customCBLs.all : queryKeys.customCBLs.readers(),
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
  if (hydrated.eligibleIssueIds) {
    // The response's pool version matches the cached pool; drop any in-flight
    // read so a pre-write list cannot overwrite the current projection (#7512).
    await client.cancelQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
  }
  // Affinity estimates refit on the reader's changed rating history (#7023);
  // refresh them without holding up this invalidation pass.
  void refreshIssueAffinity(client)
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.thread.all }),
    // Legacy read/unread and direct v2 writes change the shared card status too.
    ...(hydrated.issueCards ? [] : [client.invalidateQueries({ queryKey: queryKeys.issueCards.all })]),
    // Rating reorders the Queue; resetting drops loaded pages so they are not
    // refetched through stale cursors (#933). Other read/progress mutations
    // keep plain invalidation and its isInvalidated semantics.
    refreshQueueAfterProgress(client, { resetQueue, resetQueuePages }),
    // Direct reads/issue edits can move a series into Finished Series while the
    // shelf stays mounted; invalidate active observers without clearing data.
    // Rating keeps its own conditional reset when it marks a series completed.
    client.invalidateQueries({ queryKey: queryKeys.completed.pages() }),
    // Keep every Roll surface actively refreshed after the write.
    ...(hydrated.eligibleIssueIds ? [] : [client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })]),
    ...(hydrated.issueCards ? [] : [client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() })]),
    ...(hydrated.dieState ? [] : [client.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true })]),
    ...(hydrated.lastRead ? [] : [client.invalidateQueries({ queryKey: queryKeys.roll.lastRead(), exact: true })]),
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    // Reader context includes neighboring issues' statuses and rating counts.
    client.invalidateQueries({ queryKey: queryKeys.readerContext.all }),
    client.invalidateQueries({
      queryKey: includeAuthoringLists ? queryKeys.customCBLs.all : queryKeys.customCBLs.readers(),
      ...exceptDeletedReader(deletedListId),
    }),
    // Reading/rating actions emit logical history entries surfaced by the
    // owner-scoped Activity (History) view.
    client.invalidateQueries({ queryKey: queryKeys.activity.all }),
    // Reader Stats is derived from the same completed reads (#5694).
    client.invalidateQueries({ queryKey: queryKeys.readerStats.all }),
  ])
}

export async function invalidateAfterReaderProgress(
  client: QueryClient,
  options: {
    resetQueue?: boolean
    resetQueuePages?: boolean
    hydrated?: ReadingEligibilityInvalidationOptions['hydrated']
  } = {},
): Promise<void> {
  await invalidateReadingEligibility(client, {
    includeAuthoringLists: true,
    resetQueue: options.resetQueue,
    resetQueuePages: options.resetQueuePages,
    hydrated: options.hydrated,
  })
}
