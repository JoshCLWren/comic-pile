import { renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { useCreatorDiscoveries } from '../hooks/useCreatorDiscoveries'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import type { CreatorDiscoveryResponse } from '../types/index'

const DISCOVERIES = 'GET /api/v2/creators/discoveries'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let answer: LedgerResponse

const discoveryReads = () => ledger.requests().filter(request => `${request.method} ${request.path}` === DISCOVERIES)

function makeResponse(): CreatorDiscoveryResponse {
  return {
    views: [
      {
        mode: 'consistently_loved',
        title: 'Most consistently loved',
        description: 'High personal average on a meaningful sample.',
        min_sample: 3,
        total: 0,
        truncated: false,
        max_entries: 10,
        entries: [],
      },
    ],
    coverage: {
      rated_issues_total: 0,
      rated_issues_with_creator_metadata: 0,
      ratings_complete: true,
    },
    minimum_reliable_sample: 3,
    max_entries_per_view: 10,
  }
}

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

beforeEach(() => {
  answer = { data: makeResponse() }
  ledger = installNetworkLedger(api, { handlers: { [DISCOVERIES]: () => answer } })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('useCreatorDiscoveries', () => {
  it('fetches through the canonical query key once enabled', async () => {
    const { result } = renderHook(() => useCreatorDiscoveries(), {
      wrapper: createWrapper(),
    })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(discoveryReads()).toHaveLength(1)
    expect(result.current.data?.minimum_reliable_sample).toBe(3)
    expect(result.current.isError).toBe(false)
  })

  it('stays disabled when the exploration mode is not visible', () => {
    const { result } = renderHook(() => useCreatorDiscoveries(false), {
      wrapper: createWrapper(),
    })

    expect(result.current.isPending).toBe(true)
    expect(discoveryReads()).toHaveLength(0)
  })

  it('surfaces a failed load for the caller to explain', async () => {
    answer = { status: 500, data: { detail: 'boom' } }
    const { result } = renderHook(() => useCreatorDiscoveries(), {
      wrapper: createWrapper(),
    })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.data).toBeUndefined()
  })
})
