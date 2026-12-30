import { act, renderHook } from '../test/renderWithQueryClient'
import { beforeEach, describe, expect, it } from 'vitest'
import { useQueueBrowseState } from '../pages/QueuePage/useQueueBrowseState'

const SORT_KEY = 'comic-pile:queue-browse-sort'

describe('useQueueBrowseState', () => {
  beforeEach(() => {
    sessionStorage.clear()
  })

  it('defaults to position sort with no search', () => {
    const { result } = renderHook(() => useQueueBrowseState())
    expect(result.current.sortBy).toBe('position')
    expect(result.current.searchQuery).toBe('')
  })

  it('restores search and sort after the Queue unmounts and remounts', () => {
    const first = renderHook(() => useQueueBrowseState())
    act(() => {
      first.result.current.setSearchQuery('Daredevil')
      first.result.current.setSortBy('alphabetical')
    })
    first.unmount()

    const second = renderHook(() => useQueueBrowseState())
    expect(second.result.current.searchQuery).toBe('Daredevil')
    expect(second.result.current.sortBy).toBe('alphabetical')
  })

  it('restores a cleared search rather than a stale one', () => {
    const first = renderHook(() => useQueueBrowseState())
    act(() => first.result.current.setSearchQuery('Daredevil'))
    act(() => first.result.current.setSearchQuery(''))
    first.unmount()

    const second = renderHook(() => useQueueBrowseState())
    expect(second.result.current.searchQuery).toBe('')
  })

  it('ignores unknown stored sort values', () => {
    sessionStorage.setItem(SORT_KEY, 'bogus')
    const { result } = renderHook(() => useQueueBrowseState())
    expect(result.current.sortBy).toBe('position')
    expect(result.current.searchQuery).toBe('')
  })

  it('defaults to the unfiltered browse state', () => {
    const { result } = renderHook(() => useQueueBrowseState())
    expect(result.current.browseFilter).toBe('all')
  })

  it('restores the maintenance filter after the Queue unmounts and remounts', () => {
    const first = renderHook(() => useQueueBrowseState())
    act(() => first.result.current.setBrowseFilter('missing_cover'))
    first.unmount()

    const second = renderHook(() => useQueueBrowseState())
    expect(second.result.current.browseFilter).toBe('missing_cover')
  })

  it('restores the upcoming releases filter after remount', () => {
    const first = renderHook(() => useQueueBrowseState())
    act(() => first.result.current.setBrowseFilter('upcoming'))
    first.unmount()

    const second = renderHook(() => useQueueBrowseState())
    expect(second.result.current.browseFilter).toBe('upcoming')
  })

  it.each(['blocked', 'ready'] as const)(
    'restores the %s filter after remount',
    (filter) => {
      const first = renderHook(() => useQueueBrowseState())
      act(() => first.result.current.setBrowseFilter(filter))
      first.unmount()

      const second = renderHook(() => useQueueBrowseState())
      expect(second.result.current.browseFilter).toBe(filter)
    },
  )

  it('falls back to all for an unknown stored filter', () => {
    sessionStorage.setItem('comic-pile:queue-browse-filter', 'bogus')
    const { result } = renderHook(() => useQueueBrowseState())
    expect(result.current.browseFilter).toBe('all')
  })

  it('restores selected tags, canonicalized, and clears only the tags', () => {
    const first = renderHook(() => useQueueBrowseState())
    act(() => {
      first.result.current.setSearchQuery('Daredevil')
      first.result.current.setTagIds([12, 11, 11, -1])
    })
    expect(first.result.current.tagIds).toEqual([11, 12])
    expect(first.result.current.isTagFiltering).toBe(true)
    expect(first.result.current.isFiltering).toBe(true)
    first.unmount()

    const second = renderHook(() => useQueueBrowseState())
    expect(second.result.current.tagIds).toEqual([11, 12])
    act(() => second.result.current.setTagIds([]))
    expect(second.result.current.tagIds).toEqual([])
    expect(second.result.current.isTagFiltering).toBe(false)
    // Clearing tags leaves the rest of the browse state alone.
    expect(second.result.current.searchQuery).toBe('Daredevil')
  })

  it('ignores junk stored tag ids', () => {
    sessionStorage.setItem('comic-pile:queue-browse-tags', 'abc,0,-2,5,5')
    const { result } = renderHook(() => useQueueBrowseState())
    expect(result.current.tagIds).toEqual([5])
  })
})
