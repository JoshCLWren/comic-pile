import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { useCreatorComparison } from '../hooks/useCreatorComparison'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import type { CreatorComparisonResponse } from '../types/index'

const COMPARE = 'GET /api/v2/creators/compare'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let answer: LedgerResponse

const comparisonReads = () => ledger.requests().filter(request => `${request.method} ${request.path}` === COMPARE)

const COMPLETE_COVERAGE = {
  rated_issues_total: 4,
  rated_issues_with_creator_metadata: 4,
  ratings_complete: true,
  read_unrated_issues_total: 0,
  read_unrated_issues_with_creator_metadata: 0,
  read_unrated_complete: true,
  unread_issues_total: 0,
  unread_issues_with_creator_metadata: 0,
  upcoming_complete: true,
}

function makeResponse(): CreatorComparisonResponse {
  return {
    comparisons: {},
    coverage: COMPLETE_COVERAGE,
    insufficient_data_keys: [],
  }
}

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

/** Drain promise continuations instead of sleeping (#7152); a disabled query never schedules work. */
async function drainSettledWork(rounds = 10): Promise<void> {
  for (let round = 0; round < rounds; round += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

beforeEach(() => {
  answer = { data: makeResponse() }
  ledger = installNetworkLedger(api, { handlers: { [COMPARE]: () => answer } })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('useCreatorComparison', () => {
  it('fetches one bounded request with deduplicated sorted keys', async () => {
    const { result } = renderHook(
      () => useCreatorComparison(['creator:12', ' creator:7 ', 'creator:12']),
      { wrapper: createWrapper() },
    )

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(comparisonReads()).toHaveLength(1)
    expect(comparisonReads()[0]!.query).toEqual({ keys: ['creator:12,creator:7'] })
    expect(result.current.data?.coverage).toEqual(COMPLETE_COVERAGE)
    expect(result.current.isError).toBe(false)
  })

  it('does not fetch without at least two keys', async () => {
    renderHook(() => useCreatorComparison(null), { wrapper: createWrapper() })
    renderHook(() => useCreatorComparison([]), { wrapper: createWrapper() })
    renderHook(() => useCreatorComparison(['creator:7']), { wrapper: createWrapper() })

    await drainSettledWork()
    expect(comparisonReads()).toHaveLength(0)
  })

  it('does not fetch beyond the four-creator bound', async () => {
    renderHook(
      () =>
        useCreatorComparison(['creator:1', 'creator:2', 'creator:3', 'creator:4', 'creator:5']),
      { wrapper: createWrapper() },
    )

    await drainSettledWork()
    expect(comparisonReads()).toHaveLength(0)
  })

  it('exposes a failed comparison without data', async () => {
    answer = { status: 500, data: { detail: 'boom' } }

    const { result } = renderHook(() => useCreatorComparison(['creator:7', 'creator:12']), {
      wrapper: createWrapper(),
    })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.data).toBeUndefined()
  })
})
