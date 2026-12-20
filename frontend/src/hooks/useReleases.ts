import { useCallback } from 'react'
import { useInfiniteCollection } from '../pagination/useInfiniteCollection'
import { releasesApi, type Release, type ReleaseListResponse } from '../services/api-releases'
import { queryKeys } from '../query/queryKeys'

export const RELEASES_PAGE_SIZE = 20

type ReleasesListApi = Pick<typeof releasesApi, 'list'>

function normalizeReleasesError(error: unknown): Error | null {
  if (error == null) return null
  if (error instanceof Error) return error
  return new Error('Release notes could not be loaded.')
}

/**
 * Canonical bounded Releases list query options: the documented
 * `releases.pages` key plus the exact first-page fetch contract consumed by
 * `useReleases`.
 *
 * The backend serves keyset pages: each response carries `next_cursor` (null
 * on the last page) and the cursor lives in `pageParam`, never in the key, so
 * every page of one page size shares the stable `queryKeys.releases.list(...)`
 * prefix.
 *
 * @param limit - Page size for every keyset page.
 * @param listApi - Injectable release-list loader (defaults to the real service).
 */
export function releasesQueryOptions(
  limit: number = RELEASES_PAGE_SIZE,
  listApi: ReleasesListApi = releasesApi,
) {
  return {
    queryKey: queryKeys.releases.list({ pageSize: limit }),
    queryFn: ({ pageParam }: { pageParam: string | null }) => listApi.list(limit, pageParam),
    // SAFETY: the first page has no cursor; the cast pins the pageParam type
    // so getNextPageParam may return the server's opaque next_cursor string.
    initialPageParam: null as string | null,
    getNextPageParam: (lastPage: ReleaseListResponse) => lastPage.next_cursor ?? undefined,
  }
}

export interface ReleasesState {
  releases: Release[]
  total: number
  isPending: boolean
  isFetchingMore: boolean
  isError: boolean
  error: Error | null
  hasMore: boolean
  loadMore: () => Promise<void>
  retry: () => Promise<void>
  refetch: () => void
}

/**
 * Bounded, incremental Releases loader built on TanStack Query's infinite
 * query and the canonical `releases.pages` query key.
 *
 * The first render requests exactly one bounded page. Later pages append
 * through `loadMore` (driven by the server `next_cursor`), never by automatic
 * traversal. A failed next page retries the exact failed cursor through
 * `retry`; a failed first page retries through `refetch` inside the same
 * `retry` entry point.
 *
 * @param limit - Page size for every keyset page.
 * @param listApi - Injectable release-list loader (defaults to the real service).
 */
export function useReleases(
  limit: number = RELEASES_PAGE_SIZE,
  listApi: ReleasesListApi = releasesApi,
): ReleasesState {
  const options = releasesQueryOptions(limit, listApi)
  const query = useInfiniteCollection<Release, ReleaseListResponse, string | null>({
    ...options,
    selectPage: (page) => page.releases,
    retry: false,
  })

  const pages = query.pages
  const releases = query.items
  const total = pages[0]?.total ?? 0

  // `loadMore` depends on the stable members of the query result instead of
  // the whole result object, which React Query recreates on every render.
  // A stable identity keeps the callback usable as an effect dependency, so
  // an auto-paging effect re-runs when the paging state actually changes
  // rather than after every unrelated render.
  const { hasNextPage, isNextPageLoading, fetchNextPage, refetch: refetchPages } = query
  const loadMore = useCallback((): Promise<void> => {
    if (!hasNextPage || isNextPageLoading) {
      return Promise.resolve()
    }
    return fetchNextPage()
  }, [hasNextPage, isNextPageLoading, fetchNextPage])

  const retry = useCallback((): Promise<void> => {
    if (pages.length === 0) {
      return refetchPages()
    }
    return fetchNextPage()
  }, [pages.length, refetchPages, fetchNextPage])

  return {
    releases,
    total,
    isPending: query.isInitialLoading,
    isFetchingMore: query.isNextPageLoading,
    isError: query.isError,
    error: normalizeReleasesError(query.error),
    hasMore: query.hasNextPage,
    loadMore,
    retry,
    refetch: () => {
      void refetchPages()
    },
  }
}
