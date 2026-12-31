import { useCallback, useEffect, useRef, useState } from 'react'
import type { QueueBrowseFilter } from '../../types'
import type { QueueSortBy } from './useQueueFilters'

const SORT_KEY = 'comic-pile:queue-browse-sort'
const SEARCH_KEY = 'comic-pile:queue-browse-search'
const FILTER_KEY = 'comic-pile:queue-browse-filter'
/**
 * Tag selection storage (#8277). Tag ids belong to one reader, so the key is
 * scoped to the signed-in user exactly like the library panel's browse state:
 * a different reader signing in on the same tab can never restore the previous
 * reader's tag selection. The reader-neutral browse inputs keep their shared
 * keys above.
 */
const TAGS_KEY_PREFIX = 'comic-pile:queue-browse-tags'
/** Sessionless suffix used only while the signed-in reader is unresolved. */
const UNSCOPED_SUFFIX = 'anonymous'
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

function tagsStorageKey(userId: number | null): string {
  return `${TAGS_KEY_PREFIX}:${userId ?? UNSCOPED_SUFFIX}`
}

/** Read one reader's stored tag selection, ignoring any malformed record. */
function readTagIds(userId: number | null): number[] {
  try {
    const raw = sessionStorage.getItem(tagsStorageKey(userId))
    if (!raw) return []
    // Parse at the storage boundary: only plain positive integers survive, so
    // a corrupt record falls back to no selection instead of reaching the query.
    const parsed: unknown = JSON.parse(raw)
    if (!Array.isArray(parsed)) return []
    return parsed.filter(
      (id): id is number => Number.isInteger(id) && id > 0,
    )
  } catch {
    return []
  }
}

function writeTagIds(tagIds: readonly number[], userId: number | null): void {
  try {
    sessionStorage.setItem(tagsStorageKey(userId), JSON.stringify([...tagIds]))
  } catch {
    // Storage may be unavailable (private mode); restoration is best-effort.
  }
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
 * Queue search text, sort selection and effective-tag selection (#8277), kept
 * for the browser tab session so a round trip through a series page (browser
 * Back or the in-app breadcrumb) returns to the same filtered, sorted Queue
 * the reader left (#6185).
 *
 * Only the reader's browse inputs are stored; the result list and its count
 * are always re-derived from the server read for those inputs. The tag
 * selection is stored under the signed-in reader's own key and is never
 * shared with, or read from, Roll's saved server-side tag filters.
 *
 * @param userId - Signed-in reader id while auth is resolved; `null` keeps
 * the sessionless tag bucket instead of guessing an account.
 */
export function useQueueBrowseState(userId: number | null = null) {
  const [state, setState] = useState<QueueBrowseState>(readState)
  const [tagIds, setTagIds] = useState<number[]>(() => readTagIds(userId))
  const lastUserId = useRef(userId)

  // Account boundary: a different reader on this tab restores their own tag
  // selection (or none), never the previous reader's.
  useEffect(() => {
    if (lastUserId.current === userId) return
    lastUserId.current = userId
    setTagIds(readTagIds(userId))
  }, [userId])

  useEffect(() => {
    writeState(state)
  }, [state])

  useEffect(() => {
    writeTagIds(tagIds, userId)
  }, [tagIds, userId])

  const setSortBy = useCallback((sortBy: QueueSortBy) => {
    setState((prev) => ({ ...prev, sortBy }))
  }, [])

  const setSearchQuery = useCallback((searchQuery: string) => {
    setState((prev) => ({ ...prev, searchQuery }))
  }, [])

  const setBrowseFilter = useCallback((browseFilter: QueueBrowseFilter) => {
    setState((prev) => ({ ...prev, browseFilter }))
  }, [])

  const toggleTag = useCallback((tagId: number) => {
    setTagIds((prev) =>
      prev.includes(tagId) ? prev.filter((id) => id !== tagId) : [...prev, tagId],
    )
  }, [])

  const clearTags = useCallback(() => {
    setTagIds([])
  }, [])

  return {
    sortBy: state.sortBy,
    searchQuery: state.searchQuery,
    browseFilter: state.browseFilter,
    tagIds,
    isSearching: state.searchQuery.trim() !== '',
    isFiltering: state.browseFilter !== 'all',
    isTagFiltering: tagIds.length > 0,
    setSortBy,
    setSearchQuery,
    setBrowseFilter,
    toggleTag,
    clearTags,
  }
}
