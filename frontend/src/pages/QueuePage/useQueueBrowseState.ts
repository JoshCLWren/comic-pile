import { useCallback, useEffect, useState } from 'react'
import type { QueueBrowseFilter } from '../../types'
import type { QueueSortBy } from './useQueueFilters'

const SORT_KEY = 'comic-pile:queue-browse-sort'
const SEARCH_KEY = 'comic-pile:queue-browse-search'
const FILTER_KEY = 'comic-pile:queue-browse-filter'
const SORT_VALUES: readonly QueueSortBy[] = ['position', 'alphabetical', 'created']
const FILTER_VALUES: readonly QueueBrowseFilter[] = [
  'all',
  'unmapped',
  'missing_cover',
  'upcoming',
  'blocked',
  'ready',
]

interface QueueBrowseState {
  sortBy: QueueSortBy
  searchQuery: string
  browseFilter: QueueBrowseFilter
}

const DEFAULT_STATE: QueueBrowseState = {
  sortBy: 'position',
  searchQuery: '',
  browseFilter: 'all',
}

function readState(): QueueBrowseState {
  try {
    // Parse at the storage boundary: values are plain strings, and an unknown
    // sort/browse token falls back to the default instead of reaching the query.
    const storedSort = sessionStorage.getItem(SORT_KEY)
    const storedFilter = sessionStorage.getItem(FILTER_KEY)
    return {
      sortBy: SORT_VALUES.find((sort) => sort === storedSort) ?? DEFAULT_STATE.sortBy,
      searchQuery: sessionStorage.getItem(SEARCH_KEY) ?? DEFAULT_STATE.searchQuery,
      browseFilter:
        FILTER_VALUES.find((filter) => filter === storedFilter) ?? DEFAULT_STATE.browseFilter,
    }
  } catch {
    return DEFAULT_STATE
  }
}

function writeState(state: QueueBrowseState): void {
  try {
    sessionStorage.setItem(SORT_KEY, state.sortBy)
    sessionStorage.setItem(SEARCH_KEY, state.searchQuery)
    sessionStorage.setItem(FILTER_KEY, state.browseFilter)
  } catch {
    // Storage may be unavailable (private mode); restoration is best-effort.
  }
}

/**
 * Queue search text and sort selection, kept for the browser tab session so a
 * round trip through a series page (browser Back or the in-app breadcrumb)
 * returns to the same filtered, sorted Queue the reader left (#6185).
 *
 * Only the reader's browse inputs are stored; the result list and its count
 * are always re-derived from the server read for those inputs.
 */
export function useQueueBrowseState() {
  const [state, setState] = useState<QueueBrowseState>(readState)

  useEffect(() => {
    writeState(state)
  }, [state])

  const setSortBy = useCallback((sortBy: QueueSortBy) => {
    setState((prev) => ({ ...prev, sortBy }))
  }, [])

  const setSearchQuery = useCallback((searchQuery: string) => {
    setState((prev) => ({ ...prev, searchQuery }))
  }, [])

  const setBrowseFilter = useCallback((browseFilter: QueueBrowseFilter) => {
    setState((prev) => ({ ...prev, browseFilter }))
  }, [])

  return {
    sortBy: state.sortBy,
    searchQuery: state.searchQuery,
    browseFilter: state.browseFilter,
    isSearching: state.searchQuery.trim() !== '',
    isFiltering: state.browseFilter !== 'all',
    setSortBy,
    setSearchQuery,
    setBrowseFilter,
  }
}
