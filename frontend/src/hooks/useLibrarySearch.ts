import { useQuery } from '@tanstack/react-query'
import { librarySearchApi } from '../services/api-library-search'
import {
  librarySearchKeys,
  type LibrarySearchKeyOptions,
} from '../query/librarySearchKeys'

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
 * One bounded, owner-scoped library/Queue page. Filtering is display-only:
 * this hook never issues a mutation, so Roll eligibility is untouched.
 */
export function useLibrarySearch(filters: LibrarySearchKeyOptions, enabled = true) {
  const { pageToken, ...query } = filters
  return useQuery({
    queryKey: librarySearchKeys.list(filters),
    queryFn: () =>
      librarySearchApi.search({
        ...query,
        page_token: pageToken ?? undefined,
        limit: 25,
      }),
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
