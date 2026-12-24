import type { QueryClient, InfiniteData } from '@tanstack/react-query'
import type { Thread, Issue, RateResponsePayload } from '../types'
import type { IssueListResponse } from '../services/api-issues'
import type { EligibleIssueIdsResponse } from '../services/rollResourcesApi'
import type { IssueMutationSnapshot } from '../pages/thread-detail/issueMutationState'
import { queryKeys } from './queryKeys'
import { isObject } from '../utils/runtimeChecks'
import { applyEditedThreadToQueuePages } from './creatorsCacheEffects'
import { hydrateIssueCards, invalidateIssueCards } from './issueCardsCacheEffects'
import { invalidateAfterReaderProgress } from './readingProgressCacheEffects'
import { hydrateRollDieState } from './rollCacheEffects'

/**
 * Thread cache effects (#7422). Moved out of the central cacheEffects.ts so
 * thread, issue-page and issue-mutation changes edit only this file; behaviour,
 * keys and invalidation scope are unchanged.
 */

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

export async function applyRatedThreadCache(
  client: QueryClient,
  thread: RateResponsePayload,
): Promise<void> {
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

  // #7512: write the updated card, die state and last-read record from the
  // committed response into the cache. Only skip the matching invalidations
  // for projections the response actually carried; a partial response keeps
  // today's invalidation fallback.
  const issue = thread.issue ?? null
  const dieState = thread.die_state ?? null
  if (issue) await hydrateIssueCards(client, issue)
  if (dieState) await hydrateRollDieState(client, dieState)

  // #2720: seed the session last-read projection from the committed rate
  // response. Only write when the server actually sent a record, so a response
  // without reconciliation data cannot clobber a newer last read in the cache.
  const lastRead = thread.roll_reconciliation?.last_read
  if (lastRead) {
    await client.cancelQueries({ queryKey: queryKeys.roll.lastRead(), exact: true })
    client.setQueryData(queryKeys.roll.lastRead(), thread)
  }
  const cachedPool = client.getQueryData<EligibleIssueIdsResponse>(
    queryKeys.roll.eligibleIssueIdsAll(),
  )
  const poolIsCurrent = thread.pool_version != null
    && cachedPool?.pool_version === thread.pool_version

  await Promise.all([
    // A rating writes a new "After rating" snapshot (#3468), so the undo
    // surface must stop serving the pre-rating state the moment it commits.
    client.invalidateQueries({ queryKey: queryKeys.undo.all }),
    // A rating marks the current issue read, which can clear (or create) a
    // canonical reading blocker for any series. Every reading-boundaries read
    // lives under this prefix, so refresh it with the rest of the read state.
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    // A final rating can move an active series into Finished Series.
    ...(thread.status === 'completed'
      ? [client.resetQueries({ queryKey: queryKeys.completed.pages() })]
      : []),
    // Rating/read progress must reconcile every open view (Queue counts/rows,
    // Roll pool, History/activity, and plan/list reader blockers) without
    // requiring a hard reload.
    // Rating reorders the Queue, so the paginated loader is reset (not just
    // invalidated) to avoid refetching loaded pages through stale cursors
    // (#933). Other read/progress flows keep ordinary invalidation semantics.
    invalidateAfterReaderProgress(client, {
      resetQueue: true,
      hydrated: {
        issueCards: issue != null,
        dieState: dieState != null,
        lastRead: lastRead != null,
        eligibleIssueIds: poolIsCurrent,
      },
    }),
    // Creator ratings, averages, showcase scenes and the per-issue
    // read/rated projection are derived from saved ratings. Without this a
    // rated issue could keep rendering as "read, not rated" and the showcase
    // could keep its pre-save average (#7630, #7512).
    client.invalidateQueries({ queryKey: queryKeys.creator.all }),
    client.invalidateQueries({ queryKey: queryKeys.creators.all }),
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
 * Refresh open views after a thread rename (#5264).
 *
 * Queue rows and thread detail/summary are patched in place by the caller, so
 * this only reconciles surfaces that render thread metadata from other caches:
 * Roll pool, the current session, Reading List views, and shared issue-card
 * batches so list cards show renamed series titles. Queue order does not
 * change, so queue pages are not invalidated or reset here.
 */
export async function invalidateAfterThreadMetadataEdit(client: QueryClient): Promise<void> {
  await Promise.all([
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
    invalidateIssueCards(client),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
    // The thread page's "Next issue" line renders the series title from the
    // reading-boundary and blocking projections (#5486).
    client.invalidateQueries({ queryKey: queryKeys.dependencies.readingBoundariesAll() }),
    client.invalidateQueries({ queryKey: queryKeys.dependencies.blockingBatchAll() }),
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
