import { act, renderHook, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, useLocation } from 'react-router-dom'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useQueueCompletedSearch } from '../pages/QueuePage/useQueueCompletedSearch'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryClient } from '../query/queryClient'
import { createMockThread } from './queueThreadCardTestUtils'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { ThreadListItem } from '../types'

let transport: ReadingListTransport
let servedCompleted: ThreadListItem[]
let servedExcluded: ThreadListItem[]
let restorePages: Array<{ issues: Array<{ id: number }>; nextPageToken: string | null }>
let restoreInfinite: boolean
let failListOnce: boolean
let failListDetail: string

function LocationProbe() {
  const location = useLocation()
  return <div data-testid="location-path">{location.pathname}</div>
}

function createWrapper() {
  const Wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={queryClient}>
      <ToastProvider>
        <MemoryRouter>
          <LocationProbe />
          {children}
        </MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>
  )
  return Wrapper
}

function thread(id: number, title: string, overrides: Partial<ThreadListItem> = {}): ThreadListItem {
  return createMockThread({ id, title, ...overrides })
}
function maint(unmapped: number, missingCover: number): NonNullable<ThreadListItem['maintenance']> {
  return {
    unmapped_issue_count: unmapped,
    missing_cover_issue_count: missingCover,
    mapped_missing_cover_count: missingCover,
    affected_issue_count: 0,
    affected_issues: [],
    affected_issue_limit_reached: false,
  }
}
function upcoming(issueCount: number): NonNullable<ThreadListItem['upcoming']> {
  return { issue_count: issueCount, issue_limit_reached: false, issues: [], next_on_sale_date: '' }
}

function completedGets() {
  return transport.ledger.requests().filter(
    (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.collection?.[0] === 'completed',
  )
}

beforeEach(() => {
  queryClient.clear()
  servedCompleted = []
  servedExcluded = []
  restorePages = []
  restoreInfinite = false
  failListOnce = false
  failListDetail = 'boom'
  let infinitePage = 0
  restorePages = [{ issues: [], nextPageToken: null }]
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      const rows = collection === 'completed' ? servedCompleted : collection === 'excluded' ? servedExcluded : []
      return { data: { threads: rows, next_page_token: null, total_count: rows.length, active_count: rows.length, filtered_count: rows.length } }
    },
    'GET /api/v2/threads/42/issues': (request) => {
      if (failListOnce) {
        failListOnce = false
        return { status: 500, data: { detail: failListDetail } }
      }
      if (restoreInfinite) {
        infinitePage += 1
        return { data: { issues: [{ id: infinitePage }], next_page_token: `page-${infinitePage}` } }
      }
      const token = request.query.page_token?.[0]
      const page = token === undefined
        ? restorePages[0]
        : restorePages.find((_, index) => restorePages[index - 1]?.nextPageToken === token) ?? restorePages.at(-1)
      return { data: { issues: page?.issues ?? [], next_page_token: page?.nextPageToken ?? null } }
    },
    'POST /api/v2/issue-read-marker-removals': () => ({ data: { id: 3 } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('useQueueCompletedSearch', () => {
  it('does not search completed or excluded shelves for an empty query', async () => {
    servedCompleted = [thread(1, 'Daredevil')]
    servedExcluded = [thread(2, 'Daredevil Annual')]
    const { result } = renderHook(() => useQueueCompletedSearch('   '), { wrapper: createWrapper() })

    expect(result.current.isSearching).toBe(false)
    await waitFor(() => expect(result.current.completedMatches).toEqual([]))
    expect(result.current.excludedMatches).toEqual([])
  })

  it('treats missing shelf data as an empty match set', async () => {
    servedCompleted = []
    servedExcluded = []
    const { result } = renderHook(() => useQueueCompletedSearch('anything'), { wrapper: createWrapper() })

    await waitFor(() => expect(result.current.completedMatches).toEqual([]))
    expect(result.current.excludedMatches).toEqual([])
  })

  it('filters completed and excluded series case-insensitively and opens each', async () => {
    servedCompleted = [thread(5, 'Daredevil'), thread(6, 'Batman')]
    servedExcluded = [thread(7, 'Daredevil Annual'), thread(8, 'Superman')]
    const { result } = renderHook(() => useQueueCompletedSearch('  DaReDeViL '), { wrapper: createWrapper() })

    await waitFor(() => expect(result.current.isSearching).toBe(true))
    await waitFor(() => expect(result.current.completedMatches).toEqual([
      { id: 5, title: 'Daredevil', status: 'completed' },
    ]))
    expect(result.current.excludedMatches).toEqual([
      { id: 7, title: 'Daredevil Annual', status: 'excluded' },
    ])

    act(() => result.current.openCompletedSeries(5))
    expect(document.querySelector('[data-testid="location-path"]')?.textContent).toBe('/thread/5')
    act(() => result.current.openExcludedSeries(7))
    expect(document.querySelector('[data-testid="location-path"]')?.textContent).toBe('/thread/7')
  })

  it('surfaces completed and excluded series whose stored maintenance counts match the filter', async () => {
    servedCompleted = [
      thread(1, 'Needs Map', { maintenance: maint(2, 2) }),
      thread(2, 'No Art', { maintenance: maint(0, 1) }),
      thread(3, 'Healthy', { maintenance: maint(0, 0) }),
    ]
    servedExcluded = [
      thread(4, 'Removed Needs Map', { maintenance: maint(1, 1) }),
    ]

    const unmapped = renderHook(() => useQueueCompletedSearch('', 'unmapped'), { wrapper: createWrapper() })
    await waitFor(() => expect(unmapped.result.current.completedMatches.map((match) => match.id)).toEqual([1]))
    expect(unmapped.result.current.excludedMatches.map((match) => match.id)).toEqual([4])

    const missingCover = renderHook(() => useQueueCompletedSearch('', 'missing_cover'), { wrapper: createWrapper() })
    await waitFor(() => expect(missingCover.result.current.completedMatches.map((match) => match.id)).toEqual([1, 2]))
    expect(missingCover.result.current.excludedMatches.map((match) => match.id)).toEqual([4])
  })

  it('restores every read issue across pages before invalidating the queue', async () => {
    restorePages = [
      { issues: [{ id: 11 }, { id: 12 }], nextPageToken: 'page-2' },
      { issues: [{ id: 13 }], nextPageToken: null },
    ]
    const { result } = renderHook(() => useQueueCompletedSearch('anything'), { wrapper: createWrapper() })
    await waitFor(() => expect(completedGets().length).toBeGreaterThan(0))
    const completedBefore = completedGets().length

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })

    const listCalls = transport.ledger.requests().filter((r) => r.method === 'GET' && r.path === '/api/v2/threads/42/issues')
    expect(listCalls).toHaveLength(2)
    expect(listCalls[0]!.query.page_token?.[0]).toBeUndefined()
    expect(listCalls[1]!.query.page_token?.[0]).toBe('page-2')
    const removals = transport.calls('POST /api/v2/issue-read-marker-removals')
    expect(removals).toHaveLength(1)
    expect(jsonBody<{ issue_ids: number[] }>(removals[0]!).issue_ids).toEqual([11, 12, 13])
    expect(await screen.findByText('Restored series issues to unread')).toBeInTheDocument()
    await waitFor(() => expect(completedGets().length).toBeGreaterThan(completedBefore))
  })

  it('reports an empty restore without issuing a write', async () => {
    restorePages = [{ issues: [], nextPageToken: null }]
    const { result } = renderHook(() => useQueueCompletedSearch('anything'), { wrapper: createWrapper() })

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })

    expect(await screen.findByText('No read issues to restore')).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/issue-read-marker-removals')).toEqual([])
  })

  it('never treats a series without a maintenance projection as matching a filter', async () => {
    servedCompleted = [thread(9, 'No Projection')]
    servedExcluded = [thread(10, 'Also Missing')]

    const unmapped = renderHook(() => useQueueCompletedSearch('', 'unmapped'), { wrapper: createWrapper() })
    await waitFor(() => expect(unmapped.result.current.completedMatches).toEqual([]))
    expect(unmapped.result.current.excludedMatches).toEqual([])

    const missingCover = renderHook(() => useQueueCompletedSearch('', 'missing_cover'), { wrapper: createWrapper() })
    await waitFor(() => expect(missingCover.result.current.completedMatches).toEqual([]))

    const upcoming = renderHook(() => useQueueCompletedSearch('', 'upcoming'), { wrapper: createWrapper() })
    await waitFor(() => expect(upcoming.result.current.completedMatches).toEqual([]))
    expect(upcoming.result.current.excludedMatches).toEqual([])
  })

  it('does not list completed or removed series under blocked or ready filters', async () => {
    servedCompleted = [thread(9, 'Completed Saga')]
    servedExcluded = [thread(10, 'Removed Saga')]

    for (const browse of ['blocked', 'ready'] as const) {
      const { result } = renderHook(() => useQueueCompletedSearch('', browse), {
        wrapper: createWrapper(),
      })
      await waitFor(() => expect(result.current.isSearching).toBe(false))
      expect(result.current.completedMatches).toEqual([])
      expect(result.current.excludedMatches).toEqual([])
    }
  })

  it('matches an excluded series that carries an upcoming projection', async () => {
    servedExcluded = [
      thread(4, 'Removed Upcoming', { upcoming: upcoming(2) }),
      thread(5, 'Removed Released'),
    ]

    const { result } = renderHook(() => useQueueCompletedSearch('', 'upcoming'), { wrapper: createWrapper() })
    await waitFor(() => expect(result.current.excludedMatches.map((match) => match.id)).toEqual([4]))
  })

  it('reports a restore that exceeds the bounded page walk', async () => {
    restoreInfinite = true
    const { result } = renderHook(() => useQueueCompletedSearch('anything'), { wrapper: createWrapper() })

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })

    expect(await screen.findByText('Failed to restore unread: Unable to load every read issue for this series.')).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/issue-read-marker-removals')).toEqual([])
  })

  it('reports a restore failure without hiding the underlying detail', async () => {
    failListOnce = true
    failListDetail = 'boom'
    const { result } = renderHook(() => useQueueCompletedSearch('anything'), { wrapper: createWrapper() })
    await waitFor(() => expect(completedGets().length).toBeGreaterThan(0))
    const completedBefore = completedGets().length

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })

    expect(await screen.findByText('Failed to restore unread: boom')).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/issue-read-marker-removals')).toEqual([])
    expect(completedGets().length).toBe(completedBefore)
  })

  it('invalidates once when a failed restore is retried', async () => {
    failListOnce = true
    failListDetail = 'offline'
    restorePages = [{ issues: [{ id: 21 }], nextPageToken: null }]
    const { result } = renderHook(() => useQueueCompletedSearch('anything'), { wrapper: createWrapper() })
    await waitFor(() => expect(completedGets().length).toBeGreaterThan(0))
    const completedBefore = completedGets().length

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })
    expect(await screen.findByText('Failed to restore unread: offline')).toBeInTheDocument()
    expect(completedGets().length).toBe(completedBefore)

    await act(async () => { await result.current.handleRestoreCompletedSeries(42) })
    expect(await screen.findByText('Restored series issues to unread')).toBeInTheDocument()
    await waitFor(() => expect(completedGets().length).toBeGreaterThan(completedBefore))
  })
})
