import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

import {
  useCreatorMetricDrilldown,
  useDrilldownPresentation,
} from '../hooks/useCreatorMetricDrilldown'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import type { CreatorMetricDrilldown } from '../types/index'

const METRIC_TYPES = ['average-rating', 'rating-distribution', 'role-stats', 'series-stats'] as const
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

/** Drilldown reads the hook sent, as `metric path → query`. */
const metricReads = () => ledger.requests()
  .filter(request => request.path.startsWith('/api/v2/creators/'))
  .map(request => ({ path: request.path, query: request.query }))

function makeResponse(): CreatorMetricDrilldown {
  return {
    metric_type: 'average-rating',
    creator_key: 'creator:1',
    calculation: {
      formula: '3.5 total rating points ÷ 1 rated issues = 3.50★',
      numerator: '3.5 total rating points',
      denominator: '1 rated issues',
      percentage: '3.50★',
    },
    total_count: 1,
    included_issues: [],
    excluded_issues: [],
    pagination: { page: 1, page_size: 50, next_page_token: null, total_pages: 1 },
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
  ledger = installNetworkLedger(api, {
    handlers: Object.fromEntries(METRIC_TYPES.map(metricType => [
      `GET /api/v2/creators/creator:1/metrics/${metricType}`,
      () => ({ data: makeResponse() }),
    ])),
  })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
  vi.unstubAllGlobals()
})

describe('useCreatorMetricDrilldown', () => {
  it('fetches the generic metric drilldown with the given params', async () => {
    const { result } = renderHook(
      () => useCreatorMetricDrilldown('creator:1', 'average-rating', { page: 2 }),
      { wrapper: createWrapper() },
    )

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(metricReads()).toEqual([
      { path: '/api/v2/creators/creator:1/metrics/average-rating', query: { page: ['2'] } },
    ])
    expect(result.current.data?.total_count).toBe(1)
  })

  it('does not fetch without a creator key and metric type', async () => {
    renderHook(() => useCreatorMetricDrilldown('', 'average-rating'), {
      wrapper: createWrapper(),
    })

    await drainSettledWork()
    expect(metricReads()).toHaveLength(0)
  })

  it.each([
    ['rating-distribution', { ratingValue: '5.0', page: 1 }, { rating_value: ['5.0'], page: ['1'] }],
    ['role-stats', { role: 'writer' }, { role: ['writer'] }],
    ['series-stats', { seriesKey: 'thread:7' }, { series_key: ['thread:7'] }],
  ] as const)('passes %s filters through the live generic query', async (metricType, params, query) => {
    const { result } = renderHook(
      () => useCreatorMetricDrilldown('creator:1', metricType, params),
      { wrapper: createWrapper() },
    )
    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(metricReads()).toEqual([{ path: `/api/v2/creators/creator:1/metrics/${metricType}`, query }])
  })
})

describe('useDrilldownPresentation', () => {
  it('falls back to the modal presentation when matchMedia is unavailable', () => {
    vi.stubGlobal('matchMedia', undefined)
    const { result } = renderHook(() => useDrilldownPresentation(), {
      wrapper: createWrapper(),
    })

    expect(result.current.presentation).toBe('modal')
    expect(result.current.isDesktop).toBe(false)
  })
})
