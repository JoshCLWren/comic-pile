import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useQueueCompletedSearch } from '../pages/QueuePage/useQueueCompletedSearch'

interface MatchableMaintenance {
  unmapped_issue_count: number
  missing_cover_issue_count: number
}

interface MatchableThread {
  id: number
  title: string
  maintenance?: MatchableMaintenance
  upcoming?: { issue_count: number }
}

// SAFETY: vi.hoisted fixtures run before imports; these typed literals mirror the mocked shelf hooks' thread shapes.
const mocks = vi.hoisted(() => ({
  navigate: vi.fn(),
  showToast: vi.fn(),
  completedThreads: [] as MatchableThread[] | undefined,
  excludedThreads: [] as MatchableThread[] | undefined,
  list: vi.fn(),
  bulkMarkUnread: vi.fn(),
  invalidateAfterRecoveryUndo: vi.fn(),
}))

vi.mock('react-router-dom', () => ({ useNavigate: () => mocks.navigate }))
vi.mock('../contexts/useToast', () => ({ useToast: () => ({ showToast: mocks.showToast }) }))
vi.mock('../query/recoveryCacheEffects', () => ({
  invalidateAfterRecoveryUndo: mocks.invalidateAfterRecoveryUndo,
}))
vi.mock('../hooks/useCompletedThreads', () => ({
  useCompletedThreads: () => ({ threads: mocks.completedThreads }),
}))
vi.mock('../hooks/useQueue', () => ({
  useExcludedThreads: () => ({ threads: mocks.excludedThreads }),
}))
vi.mock('../services/api-issues', () => ({
  issuesApi: { list: mocks.list, bulkMarkUnread: mocks.bulkMarkUnread },
}))

describe('useQueueCompletedSearch', () => {
  beforeEach(() => {
    mocks.navigate.mockReset()
    mocks.showToast.mockReset()
    mocks.list.mockReset()
    mocks.bulkMarkUnread.mockReset()
    mocks.invalidateAfterRecoveryUndo.mockReset()
    mocks.completedThreads = []
    mocks.excludedThreads = []
  })

  it('does not search completed or excluded shelves for an empty query', () => {
    mocks.completedThreads = [{ id: 1, title: 'Daredevil' }]
    mocks.excludedThreads = [{ id: 2, title: 'Daredevil Annual' }]
    const { result } = renderHook(() => useQueueCompletedSearch('   '))

    expect(result.current.isSearching).toBe(false)
    expect(result.current.completedMatches).toEqual([])
    expect(result.current.excludedMatches).toEqual([])
  })

  it('treats missing shelf data as an empty match set', () => {
    mocks.completedThreads = undefined
    mocks.excludedThreads = undefined
    const { result } = renderHook(() => useQueueCompletedSearch('anything'))

    expect(result.current.completedMatches).toEqual([])
    expect(result.current.excludedMatches).toEqual([])
  })

  it('filters completed and excluded series case-insensitively and opens each', async () => {
    mocks.completedThreads = [
      { id: 5, title: 'Daredevil' },
      { id: 6, title: 'Batman' },
    ]
    mocks.excludedThreads = [
      { id: 7, title: 'Daredevil Annual' },
      { id: 8, title: 'Superman' },
    ]
    const { result } = renderHook(() => useQueueCompletedSearch('  DaReDeViL '))

    await waitFor(() => expect(result.current.isSearching).toBe(true))
    expect(result.current.completedMatches).toEqual([
      { id: 5, title: 'Daredevil', status: 'completed' },
    ])
    expect(result.current.excludedMatches).toEqual([
      { id: 7, title: 'Daredevil Annual', status: 'excluded' },
    ])

    act(() => result.current.openCompletedSeries(5))
    act(() => result.current.openExcludedSeries(7))
    expect(mocks.navigate).toHaveBeenNthCalledWith(1, '/thread/5')
    expect(mocks.navigate).toHaveBeenNthCalledWith(2, '/thread/7')
  })

  it('surfaces completed and excluded series whose stored maintenance counts match the filter', () => {
    mocks.completedThreads = [
      {
        id: 1,
        title: 'Needs Map',
        maintenance: { unmapped_issue_count: 2, missing_cover_issue_count: 2 },
      },
      {
        id: 2,
        title: 'No Art',
        maintenance: { unmapped_issue_count: 0, missing_cover_issue_count: 1 },
      },
      {
        id: 3,
        title: 'Healthy',
        maintenance: { unmapped_issue_count: 0, missing_cover_issue_count: 0 },
      },
    ]
    mocks.excludedThreads = [
      {
        id: 4,
        title: 'Removed Needs Map',
        maintenance: { unmapped_issue_count: 1, missing_cover_issue_count: 1 },
      },
    ]

    const unmapped = renderHook(() => useQueueCompletedSearch('', 'unmapped'))
    expect(unmapped.result.current.completedMatches.map((match) => match.id)).toEqual([1])
    expect(unmapped.result.current.excludedMatches.map((match) => match.id)).toEqual([4])

    const missingCover = renderHook(() => useQueueCompletedSearch('', 'missing_cover'))
    expect(missingCover.result.current.completedMatches.map((match) => match.id)).toEqual([1, 2])
    expect(missingCover.result.current.excludedMatches.map((match) => match.id)).toEqual([4])
  })

  it('restores every read issue across pages before invalidating the queue', async () => {
    mocks.list
      .mockResolvedValueOnce({ issues: [{ id: 11 }, { id: 12 }], next_page_token: 'page-2' })
      .mockResolvedValueOnce({ issues: [{ id: 13 }], next_page_token: null })
    mocks.bulkMarkUnread.mockResolvedValueOnce({ id: 3 })
    const { result } = renderHook(() => useQueueCompletedSearch('anything'))

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })

    expect(mocks.list).toHaveBeenNthCalledWith(1, 42, {
      status: 'read', page_size: 100, page_token: undefined,
    })
    expect(mocks.list).toHaveBeenNthCalledWith(2, 42, {
      status: 'read', page_size: 100, page_token: 'page-2',
    })
    expect(mocks.bulkMarkUnread).toHaveBeenCalledWith([11, 12, 13])
    expect(mocks.invalidateAfterRecoveryUndo).toHaveBeenCalledTimes(1)
    expect(mocks.showToast).toHaveBeenCalledWith('Restored series issues to unread', 'success')
  })

  it('reports an empty restore without issuing a write', async () => {
    mocks.list.mockResolvedValueOnce({ issues: [], next_page_token: null })
    const { result } = renderHook(() => useQueueCompletedSearch('anything'))

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })

    expect(mocks.showToast).toHaveBeenCalledWith('No read issues to restore', 'info')
    expect(mocks.bulkMarkUnread).not.toHaveBeenCalled()
  })

  it('never treats a series without a maintenance projection as matching a filter', () => {
    mocks.completedThreads = [{ id: 9, title: 'No Projection' }]
    mocks.excludedThreads = [{ id: 10, title: 'Also Missing' }]

    const unmapped = renderHook(() => useQueueCompletedSearch('', 'unmapped'))
    expect(unmapped.result.current.completedMatches).toEqual([])
    expect(unmapped.result.current.excludedMatches).toEqual([])

    const missingCover = renderHook(() => useQueueCompletedSearch('', 'missing_cover'))
    expect(missingCover.result.current.completedMatches).toEqual([])

    const upcoming = renderHook(() => useQueueCompletedSearch('', 'upcoming'))
    expect(upcoming.result.current.completedMatches).toEqual([])
    expect(upcoming.result.current.excludedMatches).toEqual([])
  })

  it('matches an excluded series that carries an upcoming projection', () => {
    mocks.excludedThreads = [
      { id: 4, title: 'Removed Upcoming', upcoming: { issue_count: 2 } },
      { id: 5, title: 'Removed Released' },
    ]

    const { result } = renderHook(() => useQueueCompletedSearch('', 'upcoming'))
    expect(result.current.excludedMatches.map((match) => match.id)).toEqual([4])
  })

  it('reports a restore that exceeds the bounded page walk', async () => {
    let page = 0
    mocks.list.mockImplementation(() => {
      page += 1
      return Promise.resolve({ issues: [{ id: page }], next_page_token: `page-${page}` })
    })
    const { result } = renderHook(() => useQueueCompletedSearch('anything'))

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })

    expect(mocks.showToast).toHaveBeenCalledWith(
      'Failed to restore unread: Unable to load every read issue for this series.',
      'error',
    )
    expect(mocks.bulkMarkUnread).not.toHaveBeenCalled()
  })

  it('reports a restore failure without hiding the underlying detail', async () => {
    mocks.list.mockRejectedValueOnce(new Error('boom'))
    const { result } = renderHook(() => useQueueCompletedSearch('anything'))

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })

    expect(mocks.showToast).toHaveBeenCalledWith('Failed to restore unread: boom', 'error')
    expect(mocks.bulkMarkUnread).not.toHaveBeenCalled()
    expect(mocks.invalidateAfterRecoveryUndo).not.toHaveBeenCalled()
  })

  it('invalidates once when a failed restore is retried', async () => {
    mocks.list.mockRejectedValueOnce(new Error('offline'))
    mocks.list.mockResolvedValueOnce({ issues: [{ id: 21 }], next_page_token: null })
    mocks.bulkMarkUnread.mockResolvedValueOnce({ id: 4 })
    const { result } = renderHook(() => useQueueCompletedSearch('anything'))

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })
    expect(mocks.invalidateAfterRecoveryUndo).not.toHaveBeenCalled()

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })
    expect(mocks.invalidateAfterRecoveryUndo).toHaveBeenCalledTimes(1)
  })
})
