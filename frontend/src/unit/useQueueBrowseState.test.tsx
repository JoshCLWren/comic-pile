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

  it('defaults to no tag filtering', () => {
    const { result } = renderHook(() => useQueueBrowseState())
    expect(result.current.tagIds).toEqual([])
    expect(result.current.tagLimitMessage).toBeNull()
  })

  it('toggles tags on and off', () => {
    const { result } = renderHook(() => useQueueBrowseState())
    act(() => result.current.toggleTag(1))
    expect(result.current.tagIds).toEqual([1])
    act(() => result.current.toggleTag(1))
    expect(result.current.tagIds).toEqual([])
  })

  it('stores selected tags in sessionStorage', () => {
    const { result } = renderHook(() => useQueueBrowseState())
    act(() => result.current.toggleTag(1))
    act(() => result.current.toggleTag(2))
    const stored = JSON.parse(sessionStorage.getItem('comic-pile:queue-browse-tags:anonymous') || '[]')
    expect(stored).toEqual([1, 2])
  })

  it('restores tags from sessionStorage', () => {
    sessionStorage.setItem('comic-pile:queue-browse-tags:anonymous', JSON.stringify([1, 2, 3]))
    const { result } = renderHook(() => useQueueBrowseState())
    expect(result.current.tagIds).toEqual([1, 2, 3])
  })

  it('sets tag limit message when trying to add at capacity', () => {
    const { result } = renderHook(() => useQueueBrowseState())
    // Add 20 tags to reach the limit
    act(() => {
      for (let i = 1; i <= 20; i++) {
        result.current.toggleTag(i)
      }
    })
    expect(result.current.tagIds).toHaveLength(20)
    expect(result.current.tagLimitMessage).toBeNull()

    // Try to add another tag
    act(() => result.current.toggleTag(21))
    expect(result.current.tagIds).toHaveLength(20)
    expect(result.current.tagLimitMessage).toBe(
      'You can filter by at most 20 tags. Remove a tag to add another.',
    )
  })

  it('clears tag limit message when a tag is unselected at the limit', () => {
    const { result } = renderHook(() => useQueueBrowseState())
    // Add 20 tags to reach the limit
    act(() => {
      for (let i = 1; i <= 20; i++) {
        result.current.toggleTag(i)
      }
    })
    expect(result.current.tagIds).toHaveLength(20)
    expect(result.current.tagLimitMessage).toBeNull()

    // Try to add another tag to set the limit message
    act(() => result.current.toggleTag(21))
    expect(result.current.tagLimitMessage).toBe(
      'You can filter by at most 20 tags. Remove a tag to add another.',
    )

    // Unselect a tag - this should clear the limit message and reduce count to 19
    act(() => result.current.toggleTag(1))
    expect(result.current.tagIds).toHaveLength(19)
    expect(result.current.tagLimitMessage).toBeNull()
  })
})
