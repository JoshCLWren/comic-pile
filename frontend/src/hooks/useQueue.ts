import { useCallback, useEffect, useRef } from 'react'
import { useLocation } from 'react-router-dom'
import { keepPreviousData, useMutation, useQuery } from '@tanstack/react-query'
import type { QueryClient } from '@tanstack/react-query'
import { useInfiniteCollection } from '../pagination'
import { invalidateAfterQueueMovement, invalidateAfterQueueMutation } from '../query/cacheEffects'
import { areaFocusRefetch, areaStaleTime, recheckLibraryVersion } from '../query/libraryVersionFreshness'
import { queryClient } from '../query/queryClient'
import { reconcileQueueWrite, type QueueWriteThrough } from '../query/queueWriteThroughCacheEffects'
import { queryKeys } from '../query/queryKeys'
import { queueApi } from '../services/api-queue'
import { threadsApi } from '../services/api-threads'
import { getApiErrorDetail, getApiErrorStatus } from '../utils/apiError'
import type { MoveToPositionPayload, QueueBrowseFilter, Thread, ThreadListItem, ThreadListResponse, ThreadQueryParams } from '../types'
import type { QueueSortBy } from '../pages/QueuePage/useQueueFilters'
import type { QueueSort } from '../query/queryKeys'

/** Bounded initial page size for Queue. The cursor (`next_page_token`) drives
 * every subsequent page, so later pages never need an explicit page_size. */
export const QUEUE_PAGE_SIZE = 50

/** Bounded page size for the excluded library view. Excluded series are a
 * curated shelf a reader opens deliberately, not a list they scroll, so one
 * bounded newest-first page is the whole contract. */
export const EXCLUDED_PAGE_SIZE = 50

/** Queue API surface the movement mutations depend on. A write without a
 * reply falls back to the old invalidation (#7514). */
export type QueueApi = {
  [K in 'moveToPosition' | 'moveToFront' | 'moveToBack' | 'shuffle']: (
    ...args: Parameters<(typeof queueApi)[K]>
  ) => Promise<QueueWriteThrough | void>
}

/** Thread API surface the restore mutations depend on. */
export type RestoreThreadApi = Pick<typeof threadsApi, 'restore' | 'restoreExclusionGroup'>

/** Cache reconciliation run after a queue movement mutation succeeds. */
export type QueueInvalidateFn = (client: QueryClient) => Promise<void>

/** Optional injected dependencies for queue movement mutations. */
export interface QueueMutationDeps {
  /** Injectable queue API subset; defaults to the real service. */
  api?: QueueApi
  /** Injectable cache reconciliation; defaults to `invalidateAfterQueueMovement`. */
  invalidate?: QueueInvalidateFn
}

/** Optional injected dependencies for the restore mutation. */
export interface RestoreThreadDeps {
  /** Injectable threads API subset; defaults to the real service. */
  api?: RestoreThreadApi
  /** Injectable cache reconciliation; defaults to `invalidateAfterQueueMutation`. */
  invalidate?: QueueInvalidateFn
}

type ApiSort = NonNullable<ThreadQueryParams['sort']>

function toApiSort(sort: QueueSortBy): ApiSort {
  // The backend cursor contract uses `title` for the alphabetical order.
  return sort === 'alphabetical' ? 'title' : sort
}

/**
 * Whether a failed Queue page request was rejected because its continuation
 * cursor no longer matches the current queue read.
 *
 * The list endpoint answers a cursor it cannot accept with 400 and a
 * page-token detail (for example after a reorder changed the underlying
 * order). That is not a reader-actionable failure: the canonical paginator
 * restarts the chain from the first page instead of showing it.
 */
function isStaleQueuePageToken(error: unknown): boolean {
  return getApiErrorStatus(error) === 400 && /page token/i.test(getApiErrorDetail(error))
}

/**
 * Canonical bounded Queue list query options: the documented `queue.pages`
 * key plus the exact first-page fetch contract consumed by the canonical
 * paginator (`useInfiniteCollection`) in `useQueueThreads`.
 *
 * Sharing this factory keeps speculative warm-up (route prefetch) and the
 * live screen on one contract, so a warmed first page is read by the Queue
 * screen instead of hydrating a cache no consumer reads.
 *
 * @param searchTerm - Retained search filter; empty string means no filter.
 * @param sort - Retained sort order; drives the server-side deterministic cursor.
 * @param threadsList - Injectable lazy thread-list loader (defaults to the real service).
 * @param browse - Queue browse filter (`all`, `unmapped`, `missing_cover`, `upcoming`, `blocked`, `ready`).
 * @param tags - Selected effective-tag ids for the Queue tag filter (#8277); an empty selection sends no parameter.
 */
export function queueThreadsQueryOptions(
  searchTerm?: string,
  sort: QueueSortBy = 'position',
  threadsList: Pick<typeof threadsApi, 'list'> = threadsApi,
  browse: QueueBrowseFilter = 'all',
  tags: readonly number[] = [],
) {
  const normalizedSearch = searchTerm?.trim() || undefined
  const apiSort = toApiSort(sort)
  // The canonical key form (unique, ascending) keeps one selection
  // order-independent; the request carries the same canonical string.
  const tagIds = [...new Set(tags)]
    .filter((id) => Number.isInteger(id) && id > 0)
    .sort((a, b) => a - b)

  return {
    // SAFETY: queueThreadsQueryOptions only receives canonical QueueSort values from the UI selector.
    queryKey: queryKeys.queue.list({ search: normalizedSearch, sort: sort as QueueSort, browse, tags: tagIds, pageSize: QUEUE_PAGE_SIZE }),
    queryFn: ({ pageParam }: { pageParam: string | null }) => {
      const params: ThreadQueryParams = { sort: apiSort }
      if (normalizedSearch) {
        params.search = normalizedSearch
      }
      if (browse !== 'all') {
        params.browse = browse
      }
      if (tagIds.length) {
        params.tags = tagIds.join(',')
      }
      if (!pageParam) {
        params.page_size = QUEUE_PAGE_SIZE
      }
      return threadsList.list(params, pageParam ?? undefined)
    },
    // SAFETY: null is the intentional first pageParam; the canonical paginator types it as string after the first page.
    initialPageParam: null as string | null,
    getNextPageParam: (lastPage: ThreadListResponse) => lastPage.next_page_token ?? undefined,
    // A cursor rejected after the queue reordered restarts from page one
    // silently; the reader never sees a dead-cursor error they cannot fix.
    isStalePageError: isStaleQueuePageToken,
    /**
     * Keep previously rendered queue rows on screen while a search/sort key
     * transition fetches its first page. Without this the changing key resets
     * the infinite query to an empty pending state, so the Queue page tears
     * down the list and flashes the full-screen loader on every search commit.
     * `keepPreviousData` exposes the old rows as placeholder data until the new
     * first page arrives.
     */
    placeholderData: keepPreviousData,
    refetchOnWindowFocus: areaFocusRefetch(),
  }
}

/**
 * Bounded, incremental Queue loader built on TanStack Query's infinite query
 * and the canonical `queue.pages` query key.
 *
 * The first navigation requests exactly one bounded page. Later pages are
 * appended only through `loadMore` (driven by the `next_page_token` cursor),
 * never by automatic traversal. Changing `searchTerm` or `sort` changes the
 * query key, which resets the loader to the first compatible page.
 *
 * Same-route navigation triggers a refetch to keep an already-open Queue tab
 * fresh when series are renamed or threads completed (MQA-QUEUE-010).
 *
 * @param searchTerm - Retained search filter; empty string means no filter.
 * @param sort - Retained sort order; drives the server-side deterministic cursor.
 * @param threadsList - Injectable lazy thread-list loader (defaults to the real service).
 * @param browse - Queue browse filter (`all`, `unmapped`, `missing_cover`, `upcoming`, `blocked`, `ready`).
 * @param tags - Selected effective-tag ids for the Queue tag filter (#8277).
 */
export function useQueueThreads(
  searchTerm?: string,
  sort: QueueSortBy = 'position',
  threadsList: Pick<typeof threadsApi, 'list'> = threadsApi,
  browse: QueueBrowseFilter = 'all',
  tags: readonly number[] = [],
) {
  const location = useLocation()
  const query = useInfiniteCollection<ThreadListItem, ThreadListResponse>({
    ...queueThreadsQueryOptions(searchTerm, sort, threadsList, browse, tags),
    retry: false,
    placeholderData: keepPreviousData,
    refetchOnWindowFocus: areaFocusRefetch(),
    selectPage: (page) => page.threads,
    // A cursor page can replay a row when membership changes between fetches
    // (including a focus/same-route refetch of cached cursors). Deduplicate by
    // the stable thread id so a read-only revisit never renders the same series
    // twice; distinct threads are never reordered or hidden (#3604).
    selectId: (thread) => thread.id,
  })

  // Trigger a refetch when navigating back to the queue route to update stale
  // data. This handles the already-open-tab leg of MQA-QUEUE-010 where a rename
  // or completion leaves the Queue row showing old title/state until a fresh
  // search. Never call refetch during render: that re-renders, refetches, and
  // repeats indefinitely.
  const isQueueRoute = location.pathname === '/queue'
  const lastQueueLocationKey = useRef<string | null>(null)
  const refetchQueue = query.refetch
  useEffect(() => {
    if (!isQueueRoute) return
    // The initial mount is already fetched by useInfiniteQuery.
    if (lastQueueLocationKey.current === null) {
      lastQueueLocationKey.current = location.key
      return
    }
    if (lastQueueLocationKey.current !== location.key) {
      lastQueueLocationKey.current = location.key
      // With device data, ask whether it moved instead of loading it again (#8409).
      if (!recheckLibraryVersion()) void refetchQueue()
    }
  }, [isQueueRoute, location.key, refetchQueue])

  const hasData = query.pages.length > 0
  const data = hasData ? query.items : null
  // Every response restates the authoritative whole-collection totals. Use the
  // newest successful cursor response so an append also reconciles membership
  // changes made by another tab/device since the first page (#3614).
  const newestPage = query.pages[query.pages.length - 1]
  const activeCount = newestPage?.active_count ?? null
  const filteredCount = newestPage?.filtered_count ?? null
  const excludedCount = newestPage?.excluded_count ?? null
  // Placeholder pages belong to the previous search/sort key, so never expose
  // their counts as the answer for the currently applied key.
  const isPlaceholderData = query.isPlaceholderData
  // Initial load OR an in-flight next-page append both keep already-rendered
  // rows visible: `isPending` drives the full-screen loader only before any
  // data exists, while `isNextPageLoading` drives the inline loading indicator.
  const isPending = query.isPending || query.isNextPageLoading
  // The append alone, so a consumer can read the Queue cursor to completion
  // without being confused by the combined "anything is loading" flag
  // (issue #3922).
  const isLoadingMore = query.isNextPageLoading
  const isError = query.isError
  const nextPageToken = query.nextPageToken
  // Settled responses own both numbers. A next-page append/failure does not
  // invalidate them, but a same-key refresh or replacement key must not leave
  // the previous response's count on screen while new totals are pending.
  const isReplacingCounts = query.isLoading && !query.isNextPageLoading
  const hasCurrentCounts =
    !isPlaceholderData && !isReplacingCounts && filteredCount != null && activeCount != null
  const resultCountText =
    isError && !query.isFetchNextPageError
      ? 'Series count unavailable.'
      : hasCurrentCounts
        ? `${filteredCount} of ${activeCount} series`
        : query.isLoading
          ? 'Updating series count…'
          : 'Series count unavailable.'

  const refetch = useCallback(async (): Promise<void> => {
    await query.refetch()
  }, [query])

  const loadMore = useCallback(async (): Promise<void> => {
    await query.fetchNextPage()
  }, [query])

  return {
    data,
    isPending,
    isLoadingMore,
    isError,
    refetch,
    nextPageToken,
    loadMore,
    activeCount,
    filteredCount,
    excludedCount,
    isPlaceholderData,
    isFetchNextPageError: query.isFetchNextPageError,
    resultCountText,
  }
}

/**
 * Authoritative active-series total without hydrating the paginated Queue list.
 *
 * The Roll page's shuffle confirmation has to warn about the *whole* queue, but
 * the scoped eligible-issue-ids read is bounded to the current die's eligible
 * window, which is neither authoritative nor the set a shuffle reorders
 * (#3261). Asking for a
 * single-row page returns the search-independent `active_count` total in one
 * bounded request, and the gate keeps that cost off readers who never open the
 * confirmation.
 *
 * @param enabled - Only fetch while the caller actually needs the total.
 * @param threadsList - Injectable lazy thread-list loader (defaults to the real service).
 * @returns The active-series total, or `null` while unknown or unavailable.
 */
export function useActiveSeriesCount(
  enabled: boolean,
  threadsList: Pick<typeof threadsApi, 'list'> = threadsApi,
): number | null {
  const query = useQuery({
    queryKey: queryKeys.queue.activeCount(),
    queryFn: async () => (await threadsList.list({ page_size: 1 })).active_count,
    enabled,
    // Membership moves only when a series is added, removed, or reactivated, so
    // a short window keeps a repeatedly reopened confirmation from refetching
    // while still reflecting a queue that just changed.
    staleTime: areaStaleTime(60 * 1000),
  })

  return query.data ?? null
}

/**
 * Moves a thread to an explicit queue position and reconciles queue-owned
 * read models.
 *
 * @param deps - Optional injected queue API and cache-invalidation seam.
 */
export function useMoveToPosition(deps: QueueMutationDeps = {}) {
  const { api = queueApi, invalidate = invalidateAfterQueueMovement } = deps
  const mutation = useMutation({
    mutationFn: async ({ id, position }: MoveToPositionPayload) => {
      // The reply carries what changed; read again only when it cannot be used (#7514).
      await reconcileQueueWrite(queryClient, await api.moveToPosition(id, position), queueThreadsQueryOptions().queryKey, invalidate)
    },
    onError: (error) => {
      console.error('Failed to move thread to position:', getApiErrorDetail(error))
    },
  })

  return {
    mutate: mutation.mutateAsync,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

/**
 * Moves a thread to the front of the queue and reconciles queue-owned read
 * models.
 *
 * @param deps - Optional injected queue API and cache-invalidation seam.
 */
export function useMoveToFront(deps: QueueMutationDeps = {}) {
  const { api = queueApi, invalidate = invalidateAfterQueueMovement } = deps
  const mutation = useMutation({
    mutationFn: async (id: number) => {
      // The reply carries what changed; read again only when it cannot be used (#7514).
      await reconcileQueueWrite(queryClient, await api.moveToFront(id), queueThreadsQueryOptions().queryKey, invalidate)
    },
    onError: (error) => {
      console.error('Failed to move thread to front:', getApiErrorDetail(error))
    },
  })

  return {
    mutate: mutation.mutateAsync,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

/**
 * Canonical excluded-shelf query options: the documented `excluded.pages`
 * key plus the exact bounded v2 collection fetch
 * (`collection=excluded`). Keeping the key and the fetch in one factory keeps
 * their sort/page-size literals from drifting, mirroring
 * `queueThreadsQueryOptions`, and documents that excluded enumeration uses the
 * authoritative queue-exclusion resource semantics rather than a plain status
 * filter.
 *
 * @param enabled - Only fetch while the Queue screen is mounted.
 * @param threadsList - Injectable lazy thread-list loader (defaults to the real service).
 */
export function excludedThreadsQueryOptions(
  enabled: boolean,
  threadsList: Pick<typeof threadsApi, 'listExcluded'> = threadsApi,
) {
  const sort = 'created' as const
  return {
    queryKey: queryKeys.excluded.list({ sort, pageSize: EXCLUDED_PAGE_SIZE }),
    queryFn: async () =>
      (await threadsList.listExcluded(undefined, sort, null, EXCLUDED_PAGE_SIZE)).threads,
    enabled,
    retry: false,
  }
}

/**
 * Bounded, non-paginated read of the reader's excluded library (#3807).
 *
 * "Remove from Queue" is non-destructive, so every excluded series still owns
 * its issues, read state, ratings, and mappings. This is the discoverable view
 * of that shelf and the only place a restore can be triggered from, which is
 * why it loads on its own key instead of being filtered out of the active
 * Queue response.
 *
 * @param enabled - Only fetch while the Queue screen is mounted.
 * @param threadsList - Injectable lazy thread-list loader (defaults to the real service).
 */
export function useExcludedThreads(
  enabled: boolean,
  threadsList: Pick<typeof threadsApi, 'listExcluded'> = threadsApi,
) {
  const query = useQuery(excludedThreadsQueryOptions(enabled, threadsList))

  return { threads: query.data ?? [], isPending: query.isPending, isError: query.isError }
}

/**
 * Restores an excluded series to the queue and reconciles queue-owned read
 * models.
 *
 * @param deps - Optional injected threads API and cache-invalidation seam.
 */
export function useRestoreThread(deps: RestoreThreadDeps = {}) {
  const { api = threadsApi, invalidate = invalidateAfterQueueMutation } = deps
  const mutation = useMutation({
    mutationFn: async (id: number) => {
      await api.restore(id)
      await invalidate(queryClient)
    },
    onError: (error) => {
      console.error('Failed to restore thread to queue:', getApiErrorDetail(error))
    },
  })

  return {
    mutate: mutation.mutateAsync,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

/**
 * Restores a bulk exclusion group to the queue (issue #5435).
 *
 * @param deps - Optional injected threads API and cache-invalidation seam.
 */
export function useRestoreExclusionGroup(deps: RestoreThreadDeps = {}) {
  const { api = threadsApi, invalidate = invalidateAfterQueueMutation } = deps
  const mutation = useMutation({
    mutationFn: async (groupId: number) => {
      await api.restoreExclusionGroup(groupId)
      await invalidate(queryClient)
    },
    onError: (error) => {
      console.error('Failed to restore exclusion group:', getApiErrorDetail(error))
    },
  })

  return {
    mutate: mutation.mutateAsync,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

/**
 * Moves a thread to the back of the queue and reconciles queue-owned read
 * models.
 *
 * @param deps - Optional injected queue API and cache-invalidation seam.
 */
export function useMoveToBack(deps: QueueMutationDeps = {}) {
  const { api = queueApi, invalidate = invalidateAfterQueueMovement } = deps
  const mutation = useMutation({
    mutationFn: async (id: number) => {
      // The reply carries what changed; read again only when it cannot be used (#7514).
      await reconcileQueueWrite(queryClient, await api.moveToBack(id), queueThreadsQueryOptions().queryKey, invalidate)
    },
    onError: (error) => {
      console.error('Failed to move thread to back:', getApiErrorDetail(error))
    },
  })

  return {
    mutate: mutation.mutateAsync,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

/**
 * Shuffles the queue and reconciles queue-owned read models.
 *
 * @param deps - Optional injected queue API and cache-invalidation seam.
 */
export function useShuffleQueue(deps: QueueMutationDeps = {}) {
  const { api = queueApi, invalidate = invalidateAfterQueueMovement } = deps
  const mutation = useMutation({
    mutationFn: async () => {
      // The reply carries what changed; read again only when it cannot be used (#7514).
      await reconcileQueueWrite(queryClient, await api.shuffle(), queueThreadsQueryOptions().queryKey, invalidate)
    },
    onError: (error) => {
      console.error('Failed to shuffle queue:', getApiErrorDetail(error))
    },
  })

  return {
    mutate: mutation.mutateAsync,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

