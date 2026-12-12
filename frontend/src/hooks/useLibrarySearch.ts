import { useQuery } from '@tanstack/react-query'
import { librarySearchApi } from '../services/api-library-search'
import type { LibrarySearchResponse } from '../services/api-library-search'
import {
  librarySearchKeys,
  type LibrarySearchKeyOptions,
} from '../query/librarySearchKeys'
import { useInfiniteCollection } from '../pagination/useInfiniteCollection'

type SearchItem = LibrarySearchResponse['items'][number]

/** One bounded request per page; the server enforces the same bound. */
const LIBRARY_SEARCH_PAGE_SIZE = 25

/**
 * Read-only provider facet catalog plus the viewer's effective tags (#5959).
 * `q` narrows each group in place to relevant suggestions.
 */
export function useLibraryFacets(q?: string, enabled = true) {
  return useQuery({
    queryKey: librarySearchKeys.facets(q),
    queryFn: () => librarySearchApi.facets({ q: q?.trim() || undefined, limit: 12 }),
    enabled,
  })
}

/**
 * One bounded, owner-scoped library/Queue search (#6645).
 *
 * The first page loads whenever the panel is open so an unfiltered empty
 * collection is distinguishable from a filtered no-match. Later pages follow
 * the server's opaque keyset token through the shared paginator, keeping the
 * canonical filter key and the same 25-row request bound as before. Filtering
 * is display-only: this hook never issues a mutation, so Roll eligibility is
 * untouched.
 */
export function useLibrarySearch(filters: LibrarySearchKeyOptions, enabled = true) {
  const { pageToken: _pageToken, q, ...query } = filters
  return useInfiniteCollection<SearchItem, LibrarySearchResponse>({
    queryKey: librarySearchKeys.list(filters),
    queryFn: ({ pageParam }) =>
      librarySearchApi.search({
        ...query,
        q: q?.trim() || undefined,
        page_token: pageParam ?? undefined,
        limit: LIBRARY_SEARCH_PAGE_SIZE,
      }),
    // SAFETY: the first page has no cursor; every later page parameter is the
    // server's opaque string token.
    initialPageParam: null as string | null,
    getNextPageParam: (lastPage) => lastPage.next_page_token ?? null,
    selectPage: (page) => page.items,
    // The server may repeat the boundary row on the next page; the shared
    // paginator drops the repeat so the rendered list keeps server order
    // without the component re-deriving deduplication.
    selectId: (item) => item.issue_id,
    enabled,
  })
}

/** Whether any user-visible filter is active. */
export function hasLibraryFilters(filters: LibrarySearchKeyOptions): boolean {
  return Boolean(
    filters.q?.trim() ||
      filters.tag ||
      filters.character ||
      filters.team ||
      filters.creator ||
      filters.story_arc,
  )
}
