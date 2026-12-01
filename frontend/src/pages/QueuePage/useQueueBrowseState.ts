import { useCallback, useEffect, useState } from 'react'
import type { QueueSortBy } from './useQueueFilters'

const STORAGE_KEY = 'comic-pile:queue-browse-state'
const SORT_VALUES: readonly QueueSortBy[] = ['position', 'alphabetical', 'created']

interface QueueBrowseState {
  sortBy: QueueSortBy
  searchQuery: string
}

const DEFAULT_STATE: QueueBrowseState = { sortBy: 'position', searchQuery: '' }

function isSortBy(value: unknown): value is QueueSortBy {
  return typeof value === 'string' && SORT_VALUES.some((sort) => sort === value)
}

function readState(): QueueBrowseState {
  if (typeof sessionStorage === 'undefined') {
    return DEFAULT_STATE
  }
  try {
    const raw = sessionStorage.getItem(STORAGE_KEY)
    if (!raw) {
      return DEFAULT_STATE
    }
    const parsed: unknown = JSON.parse(raw)
    if (typeof parsed !== 'object' || parsed === null) {
      return DEFAULT_STATE
    }
    const { sortBy, searchQuery } = parsed as Record<string, unknown>
    return {
      sortBy: isSortBy(sortBy) ? sortBy : DEFAULT_STATE.sortBy,
      searchQuery: typeof searchQuery === 'string' ? searchQuery : DEFAULT_STATE.searchQuery,
    }
  } catch {
    return DEFAULT_STATE
  }
}

function writeState(state: QueueBrowseState): void {
  if (typeof sessionStorage === 'undefined') {
    return
  }
  try {
    sessionStorage.setItem(STORAGE_KEY, JSON.stringify(state))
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
