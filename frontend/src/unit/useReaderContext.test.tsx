import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { useReaderContext } from '../hooks/useReaderContext'
import api from '../services/api'
import { installNetworkLedger, type LedgerResponse, type NetworkLedger } from '../test/network-budget/requestLedger'
import type { ReaderContextResponse } from '../types'

const READER_CONTEXT = 'GET /api/v2/issues/7/reader-context'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let answers: Array<() => LedgerResponse>

/** Reader-context requests the hook sent. */
const contextRequests = () => ledger.requests().filter(request => `${request.method} ${request.path}` === READER_CONTEXT)

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

function context(issueId: number): ReaderContextResponse {
  return {
    issue_id: issueId,
    series: {
      identity_source: 'unavailable',
      canonical_series_id: null,
      series_name: null,
      average_rating: null,
      ratings_count: 0,
      previous_issue: null,
      recent_ratings: [],
      highest_rating: null,
      lowest_rating: null,
    },
    crossovers: [],
    local_chain: {
      issues: [{ issue_id: issueId, issue_number: '3', position: 1, status: 'unread', relation: 'current', rating: null, crossover_memberships: [] }],
      edges: [],
    },
  }
}

beforeEach(() => {
  answers = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [READER_CONTEXT]: () => (answers.shift() ?? (() => ({ data: context(7) })))(),
    },
  })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

it('never requests reader context while disabled or without an issue id', () => {
  const wrapper = createWrapper()
  const disabled = renderHook(() => useReaderContext(7, false), { wrapper })
  expect(disabled.result.current).toEqual({ context: null, isLoading: false, error: null, refetch: expect.any(Function) })
  const withoutIssue = renderHook(() => useReaderContext(null), { wrapper })
  expect(withoutIssue.result.current).toEqual({ context: null, isLoading: false, error: null, refetch: expect.any(Function) })
  expect(ledger.requests()).toEqual([])
})

it('requests and returns the reader context for an enabled issue id', async () => {
  const wrapper = createWrapper()
  const { result } = renderHook(() => useReaderContext(7), { wrapper })
  await waitFor(() => expect(result.current.context?.issue_id).toBe(7))
  expect(contextRequests()).toHaveLength(1)
})

it('enables a query when it flips from disabled to enabled and returns the empty state when flipped back', async () => {
  const wrapper = createWrapper()
  const { result, rerender } = renderHook(
    ({ issueId, enabled }: { issueId: number | null; enabled: boolean }) => useReaderContext(issueId, enabled),
    { wrapper, initialProps: { issueId: 7, enabled: false } },
  )
  expect(ledger.requests()).toEqual([])
  rerender({ issueId: 7, enabled: true })
  await waitFor(() => expect(result.current.context?.issue_id).toBe(7))
  rerender({ issueId: 7, enabled: false })
  expect(result.current).toEqual({ context: null, isLoading: false, error: null, refetch: expect.any(Function) })
})

it('exposes a refetch bound to the enabled query', async () => {
  const wrapper = createWrapper()
  answers = [() => ({ data: context(7) }), () => ({ data: context(9) })]
  const { result } = renderHook(() => useReaderContext(7), { wrapper })
  await waitFor(() => expect(result.current.context?.issue_id).toBe(7))
  await act(async () => {
    result.current.refetch()
  })
  await waitFor(() => expect(result.current.context?.issue_id).toBe(9))
  expect(contextRequests()).toHaveLength(2)
})

it('normalizes non-Error failures and preserves the transport Error', async () => {
  answers = [() => {
    // A transport that rejects with a bare string exercises the non-Error fallback.
    throw 'string failure'
  }]
  const stringWrapper = createWrapper()
  const stringResult = renderHook(() => useReaderContext(7), { wrapper: stringWrapper })
  await waitFor(() => expect(stringResult.result.current.error).toBeInstanceOf(Error))
  expect(stringResult.result.current.error?.message).toBe('Unable to load reader context')

  answers = [() => ({ status: 503 })]
  const errorWrapper = createWrapper()
  const errorResult = renderHook(() => useReaderContext(7), { wrapper: errorWrapper })
  await waitFor(() => expect(errorResult.result.current.error).toBeInstanceOf(Error))
  expect(errorResult.result.current.error?.message).toBe('Request failed with status code 503')
})