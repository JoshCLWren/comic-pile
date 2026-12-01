import { act, renderHook } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import { useQueueBrowseState } from '../pages/QueuePage/useQueueBrowseState'

const KEY = 'comic-pile:queue-browse-state'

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

  it('ignores malformed or unknown stored values', () => {
    sessionStorage.setItem(KEY, JSON.stringify({ sortBy: 'bogus', searchQuery: 42 }))
    const { result } = renderHook(() => useQueueBrowseState())
    expect(result.current.sortBy).toBe('position')
    expect(result.current.searchQuery).toBe('')

    sessionStorage.setItem(KEY, '{not json')
    const again = renderHook(() => useQueueBrowseState())
    expect(again.result.current.sortBy).toBe('position')
  })
})
