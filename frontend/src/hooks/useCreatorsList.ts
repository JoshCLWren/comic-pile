import { useCallback } from 'react'
import { useInfiniteCollection } from '../pagination/useInfiniteCollection'
import { creatorsApi } from '../services/api-creators'
import type { CreatorListItem, CreatorListResponse } from '../services/api-creators'
import { creatorAreaFocusRefetch, creatorAreaGcTime, creatorAreaStaleTime } from '../query/creatorVersionFreshness'
import { queryKeys } from '../query/queryKeys'

/** Bounded page size for the personal creator browse list (backend max is 50). */
export const CREATOR_LIST_PAGE_SIZE = 20

/** Server-side browse orderings exposed by `GET /api/v2/creators`. */
export type CreatorListSort = 'name' | 'ratings_count' | 'average_rating'

/** Normalized browse selection; a blank search is stored as `undefined`. */
export interface CreatorListSelection {
  search?: string
  sort?: CreatorListSort
  limit?: number
  minRatings?: number
}

type CreatorsListApi = Pick<typeof creatorsApi, 'getList'>
type CreatorListPage = { kind: 'cursor'; value: string } | { kind: 'legacy'; value: number }

/**
 * Canonical bounded creator discovery query options: the documented
 * `creators.list` key plus the exact first-page fetch contract consumed by
 * `useCreatorsList`.
 *
 * The backend returns an opaque `next_cursor` in the page, which lives in
 * `pageParam`, never in the query key. A page that returns
 * no rows always ends the collection, which keeps the "load more" trigger from
 * spinning on a short or filtered page.
 */
export function creatorListQueryOptions(
  selection: CreatorListSelection,
  listApi: CreatorsListApi = creatorsApi,
) {
  const search = selection.search?.trim() || undefined
  const sort = selection.sort ?? 'name'
  const limit = selection.limit ?? CREATOR_LIST_PAGE_SIZE
  const minRatings =
    selection.minRatings !== undefined && selection.minRatings > 0
      ? selection.minRatings
      : undefined

  return {
    queryKey: queryKeys.creators.list({ search, sort, limit, minRatings }),
    queryFn: ({ pageParam, signal }: { pageParam: CreatorListPage; signal: AbortSignal }) =>
      listApi.getList(
        { search, sort, limit, min_ratings: minRatings,
          ...(pageParam.kind === 'cursor' ? { cursor: pageParam.value } : { offset: pageParam.value }) },
        { signal },
      ),
    initialPageParam: { kind: 'legacy', value: 0 } satisfies CreatorListPage,
    getNextPageParam: (lastPage: CreatorListResponse): CreatorListPage | undefined => {
      if (lastPage.items.length === 0) return undefined
      if (lastPage.next_cursor !== undefined) {
        return lastPage.next_cursor === null ? undefined : { kind: 'cursor', value: lastPage.next_cursor }
      }
      // One-release compatibility for a previously deployed server.
      const nextOffset = lastPage.offset + lastPage.items.length
      return nextOffset < lastPage.total ? { kind: 'legacy', value: nextOffset } : undefined
    },
  }
}

export interface CreatorsListState {
  /** Every loaded row in server order, de-duplicated by canonical creator key. */
  items: CreatorListItem[]
  /** Total creators matching the current search/order before pagination. */
  total: number
  /** Metadata coverage reported by the backend for this selection. */
  coverage: CreatorListResponse['coverage'] | null
  isPending: boolean
  isFetchingMore: boolean
  isError: boolean
  error: unknown
  hasMore: boolean
  loadMore: () => Promise<void>
  refetch: () => void
}

/**
 * Bounded, incremental personal creator browse loader (issue #2774).
 *
 * The first visit requests exactly one bounded page from the #2775 discovery
 * contract. Later pages append through `loadMore`, so already rendered rows
 * stay on screen, the selection/order stays stable, and a canonical creator can
 * never render twice when the server repeats a row across a page boundary.
 *
 * @param selection - Retained search/order/minimum-rated selection.
 * @param listApi - Injectable lazy list loader (defaults to the real service).
 * @param enabled - False keeps the browse read unmounted, so a withheld screen
 *   section (for example Creators hidden behind an optional view mode) sends no
 *   `/creators` request at all (#7620).
 */
export function useCreatorsList(
  selection: CreatorListSelection,
  listApi: CreatorsListApi = creatorsApi,
  enabled = true,
): CreatorsListState {
  const query = useInfiniteCollection<CreatorListItem, CreatorListResponse, CreatorListPage>({
    ...creatorListQueryOptions(selection, listApi),
    selectPage: (page) => page.items,
    // Boundary repeats are removed by the shared paginator, not a local set.
    selectId: (item) => item.canonical_creator_key,
    enabled,
    retry: false,
    staleTime: creatorAreaStaleTime(5 * 60 * 1000), // 5 minutes, or the library version's grace
    gcTime: creatorAreaGcTime(),
    refetchOnWindowFocus: creatorAreaFocusRefetch(),
  })

  const pages = query.pages
  const firstPage = pages[0] ?? null

  const loadMore = useCallback((): Promise<void> => {
    if (!query.hasNextPage || query.isNextPageLoading) {
      return Promise.resolve()
    }
    return query.fetchNextPage()
  }, [query])

  return {
    items: query.items,
    total: firstPage?.total ?? 0,
    coverage: firstPage?.coverage ?? null,
    isPending: query.isInitialLoading,
    isFetchingMore: query.isNextPageLoading,
    isError: query.isError,
    error: query.error,
    hasMore: query.hasNextPage,
    loadMore,
    refetch: () => {
      void query.refetch()
    },
  }
}
