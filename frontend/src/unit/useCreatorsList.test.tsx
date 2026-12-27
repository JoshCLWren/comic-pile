import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { useCreatorsList, CREATOR_LIST_PAGE_SIZE } from '../hooks/useCreatorsList'
import api from '../services/api'
import type { CreatorListItem, CreatorListResponse } from '../services/api-creators'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const LIST = 'GET /api/v2/creators'
const PAGE_SIZE = String(CREATOR_LIST_PAGE_SIZE)
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
/** Pages the creators endpoint answers in order; the last one repeats. */
let pages: CreatorListResponse[]
let listFails: boolean

const COMPLETE_COVERAGE = {
  rated_issues_total: 4,
  rated_issues_with_creator_metadata: 4,
  ratings_complete: true,
  read_unrated_issues_total: 1,
  read_unrated_issues_with_creator_metadata: 1,
  read_unrated_complete: true,
  unread_issues_total: 2,
  unread_issues_with_creator_metadata: 2,
  upcoming_complete: true,
}

function makeItem(overrides: Partial<CreatorListItem> & { canonical_creator_key: string }): CreatorListItem {
  return {
    display_name: 'A Creator',
    normalized_roles: ['writer'],
    average_rating: 4,
    ratings_count: 1,
    ...overrides,
  }
}

function makePage(overrides: Partial<CreatorListResponse> = {}): CreatorListResponse {
  return {
    items: [],
    total: 0,
    limit: CREATOR_LIST_PAGE_SIZE,
    offset: 0,
    coverage: COMPLETE_COVERAGE,
    ...overrides,
  }
}

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

/** The query string of every creators list request, in the order they were sent. */
function listQueries() {
  return ledger
    .requests()
    .filter((request) => `${request.method} ${request.path}` === LIST)
    .map((request) => request.query)
}

function answerWith(...answers: CreatorListResponse[]) {
  pages = answers
}

beforeEach(() => {
  pages = [makePage()]
  listFails = false
  ledger = installNetworkLedger(api, {
    handlers: {
      [LIST]: () => {
        if (listFails) throw new Error('boom')
        const page = pages.length > 1 ? pages.shift() : pages[0]
        return { data: page }
      },
    },
  })
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

describe('useCreatorsList', () => {
  it('requests one bounded page with the normalized selection', async () => {
    answerWith(makePage({ items: [makeItem({ canonical_creator_key: 'creator:1' })], total: 1 }))

    const { result } = renderHook(() => useCreatorsList({ search: '  bkv  ' }), { wrapper: createWrapper() })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    // The first page sends no offset; the search is trimmed before it is sent.
    expect(listQueries()).toEqual([{ search: ['bkv'], sort: ['name'], limit: [PAGE_SIZE] }])
    expect(result.current.items).toHaveLength(1)
    expect(result.current.total).toBe(1)
    expect(result.current.coverage).toEqual(COMPLETE_COVERAGE)
    expect(result.current.hasMore).toBe(false)
  })

  it('appends the next page without dropping loaded rows', async () => {
    answerWith(
      makePage({
        items: [
          makeItem({ canonical_creator_key: 'creator:1' }),
          makeItem({ canonical_creator_key: 'creator:2' }),
        ],
        total: 3,
        next_cursor: 'opaque-list-key',
      }),
      makePage({
        items: [makeItem({ canonical_creator_key: 'creator:3' })],
        total: 3,
        offset: 0,
        next_cursor: null,
      }),
    )

    const { result } = renderHook(() => useCreatorsList({}), { wrapper: createWrapper() })

    await waitFor(() => expect(result.current.items).toHaveLength(2))
    expect(result.current.hasMore).toBe(true)

    await act(async () => {
      await result.current.loadMore()
    })

    await waitFor(() => expect(result.current.items).toHaveLength(3))
    expect(listQueries().at(-1)).toEqual({ sort: ['name'], limit: [PAGE_SIZE], cursor: ['opaque-list-key'] })
    expect(result.current.items.map((item) => item.canonical_creator_key)).toEqual([
      'creator:1',
      'creator:2',
      'creator:3',
    ])
    expect(result.current.hasMore).toBe(false)
  })

  it('never repeats a canonical creator across a page boundary', async () => {
    answerWith(
      makePage({
        items: [
          makeItem({ canonical_creator_key: 'creator:1', display_name: 'Alex' }),
          makeItem({ canonical_creator_key: 'creator:2', display_name: 'Alex' }),
        ],
        total: 3,
      }),
      makePage({
        items: [
          makeItem({ canonical_creator_key: 'creator:2', display_name: 'Alex' }),
          makeItem({ canonical_creator_key: 'creator:3', display_name: 'Alex' }),
        ],
        total: 3,
        offset: 2,
      }),
    )

    const { result } = renderHook(() => useCreatorsList({}), { wrapper: createWrapper() })

    await waitFor(() => expect(result.current.items).toHaveLength(2))
    await act(async () => {
      await result.current.loadMore()
    })

    await waitFor(() => expect(result.current.items).toHaveLength(3))
    expect(result.current.items.map((item) => item.canonical_creator_key)).toEqual([
      'creator:1',
      'creator:2',
      'creator:3',
    ])
  })

  it('stops paginating on a short page so the trigger cannot loop', async () => {
    answerWith(makePage({ items: [], total: 12 }))

    const { result } = renderHook(() => useCreatorsList({}), { wrapper: createWrapper() })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(result.current.items).toEqual([])
    expect(result.current.total).toBe(12)
    expect(result.current.hasMore).toBe(false)

    await act(async () => {
      await result.current.loadMore()
    })
    expect(listQueries()).toHaveLength(1)
  })

  it('sends the selected server-side ordering', async () => {
    const { result } = renderHook(() => useCreatorsList({ sort: 'average_rating' }), {
      wrapper: createWrapper(),
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(listQueries()).toEqual([expect.objectContaining({ sort: ['average_rating'] })])
  })

  it('exposes a failed load without any rows', async () => {
    listFails = true

    const { result } = renderHook(() => useCreatorsList({}), { wrapper: createWrapper() })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.items).toEqual([])
    expect(result.current.coverage).toBeNull()
  })

  it('refetches the current selection on demand', async () => {
    answerWith(makePage({ total: 1 }))

    const { result } = renderHook(() => useCreatorsList({ sort: 'ratings_count' }), {
      wrapper: createWrapper(),
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(listQueries()).toHaveLength(1)

    await act(async () => {
      result.current.refetch()
    })

    await waitFor(() => expect(listQueries()).toHaveLength(2))
    expect(listQueries().at(-1)).toEqual({ sort: ['ratings_count'], limit: [PAGE_SIZE] })
  })

  it('ignores a load-more request when there is no next page', async () => {
    answerWith(makePage({ items: [makeItem({ canonical_creator_key: 'creator:1' })], total: 1 }))

    const { result } = renderHook(() => useCreatorsList({}), { wrapper: createWrapper() })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(result.current.hasMore).toBe(false)

    await act(async () => {
      await result.current.loadMore()
    })

    expect(listQueries()).toHaveLength(1)
  })

  it('sends no request while disabled and reads one page once enabled', async () => {
    // A withheld screen section (Creators hidden behind an exclusive view mode)
    // must cost no `/creators` read at all (#7620).
    const { result, rerender } = renderHook(
      ({ enabled }: { enabled: boolean }) => useCreatorsList({}, undefined, enabled),
      { wrapper: createWrapper(), initialProps: { enabled: false } },
    )

    await act(async () => {})
    expect(listQueries()).toHaveLength(0)
    expect(result.current.isPending).toBe(true)

    rerender({ enabled: true })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(listQueries()).toEqual([{ sort: ['name'], limit: [PAGE_SIZE] }])
  })
})
