import { renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, describe, expect, it } from 'vitest'
import { useThreadIssueCreators } from '../hooks/useThreadIssueCreators'
import api from '../services/api'
import type { ThreadIssueCreatorsResponse } from '../services/api-issues'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const CREDITS = 'GET /api/v2/threads/1/creatorCredits'
const originalAdapter = api.defaults.adapter

/** Serve thread 1's credit pages in order, repeating the last page once exhausted. */
function serveCreditPages(pages: ThreadIssueCreatorsResponse[]): NetworkLedger {
  let served = 0
  return installNetworkLedger(api, {
    handlers: { [CREDITS]: () => ({ data: pages[Math.min(served++, pages.length - 1)] }) },
  })
}

const creditQueries = (ledger: NetworkLedger) => ledger.requests()
  .filter(request => `${request.method} ${request.path}` === CREDITS)
  .map(request => request.query)

function createWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('useThreadIssueCreators v2 credit projection (#5706)', () => {
  it('drains bounded v2 pages into one issue-keyed map', async () => {
    const ledger = serveCreditPages([
      {
        thread_id: 1,
        issues: [{ issue_id: 1, creators: [{ creator_id: 7, name: 'Writer', roles: ['writer'] }] }],
        total_count: 2,
        page_size: 100,
        next_page_token: '1',
      },
      {
        thread_id: 1,
        issues: [{ issue_id: 2, creators: [{ creator_id: 9, name: 'Artist', roles: ['artist'] }] }],
        total_count: 2,
        page_size: 100,
        next_page_token: null,
      },
    ])

    const { result } = renderHook(() => useThreadIssueCreators(1), {
      wrapper: createWrapper(),
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(result.current.isError).toBe(false)
    expect([...result.current.creatorsByIssueId.keys()]).toEqual([1, 2])
    expect(result.current.creatorsByIssueId.get(1)?.[0]?.name).toBe('Writer')
    expect(result.current.creatorsByIssueId.get(2)?.[0]?.name).toBe('Artist')
    expect(creditQueries(ledger)).toEqual([
      { page_size: ['100'] },
      { page_size: ['100'], page_token: ['1'] },
    ])
  })

  it('stops when a continuation token repeats', async () => {
    const ledger = serveCreditPages([{
      thread_id: 1,
      issues: [],
      total_count: 0,
      page_size: 100,
      next_page_token: 'loop',
    }])

    const { result } = renderHook(() => useThreadIssueCreators(1), {
      wrapper: createWrapper(),
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(creditQueries(ledger)).toHaveLength(2)
    expect(result.current.creatorsByIssueId.size).toBe(0)
  })
})
