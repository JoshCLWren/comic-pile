import { renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import { useComicVineIssueIntelligence } from '../hooks/useComicVineIssueIntelligence'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

/** Intelligence reads the hook sent, as path and query. */
const intelligenceReads = () => ledger.requests()
  .filter(request => /^\/api\/v2\/issues\/\d+\/comicvine$/.test(request.path))
  .map(request => ({ path: request.path, query: request.query }))

/** Serve every ComicVine intelligence read for issues 7 and 8 as a failure. */
function failIntelligenceReads(status: number) {
  ledger = installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/issues/7/comicvine': () => ({ status, data: { detail: 'unavailable' } }),
      'GET /api/v2/issues/8/comicvine': () => ({ status, data: { detail: 'unavailable' } }),
    },
  })
}

/** A client whose explicit retry budget proves the related read overrides it. */
function makeWrapper() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { retry: 3, retryDelay: 0 },
      mutations: { retry: false },
    },
  })
  return ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
}

describe('useComicVineIssueIntelligence related discovery (#6194)', () => {
  beforeEach(() => {
    failIntelligenceReads(504)
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
  })

  it('does not auto-retry the expensive related read; a truthful error and explicit Retry own recovery', async () => {
    const { result } = renderHook(
      () => useComicVineIssueIntelligence(7, { enabled: true, includeRelated: true, identity: '7:100' }),
      { wrapper: makeWrapper() },
    )

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(intelligenceReads()).toEqual([
      { path: '/api/v2/issues/7/comicvine', query: { include_related: ['true'] } },
    ])
  })

  it('keeps the shared retry policy for the ordinary intelligence read', async () => {
    failIntelligenceReads(503)

    const { result } = renderHook(
      () => useComicVineIssueIntelligence(8),
      { wrapper: makeWrapper() },
    )

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(intelligenceReads()).toHaveLength(4)
  })
})
