import { useCallback, useEffect, useState } from 'react'
import type { QueueSortBy } from './useQueueFilters'

const SORT_KEY = 'comic-pile:queue-browse-sort'
const SEARCH_KEY = 'comic-pile:queue-browse-search'
const SORT_VALUES: readonly QueueSortBy[] = ['position', 'alphabetical', 'created']

interface QueueBrowseState {
  sortBy: QueueSortBy
  searchQuery: string
}

const DEFAULT_STATE: QueueBrowseState = { sortBy: 'position', searchQuery: '' }

function readState(): QueueBrowseState {
  try {
    // Parse at the storage boundary: values are plain strings, and an unknown
    // sort token falls back to the default instead of reaching the query.
    const storedSort = sessionStorage.getItem(SORT_KEY)
    return {
      sortBy: SORT_VALUES.find((sort) => sort === storedSort) ?? DEFAULT_STATE.sortBy,
      searchQuery: sessionStorage.getItem(SEARCH_KEY) ?? DEFAULT_STATE.searchQuery,
    }
  } catch {
    return DEFAULT_STATE
  }
}

function writeState(state: QueueBrowseState): void {
  try {
    sessionStorage.setItem(SORT_KEY, state.sortBy)
    sessionStorage.setItem(SEARCH_KEY, state.searchQuery)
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

  return { sortBy: state.sortBy, searchQuery: state.searchQuery, setSortBy, setSearchQuery }
}
