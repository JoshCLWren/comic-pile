import { renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useReleaseSources, useEnableReleaseSource } from '../hooks/useReleaseSources'
import api from '../services/api'
import { installNetworkLedger, type LedgerResponse, type NetworkLedger } from '../test/network-budget/requestLedger'

const LIST = 'GET /api/v2/continuity-plans/12/release-sources/reader'
const UPDATE = 'PATCH /api/v2/continuity-plans/release-sources/901'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let updateAnswer: () => LedgerResponse

/** Requests the hooks sent, as `METHOD path`. */
const sent = () => ledger.requests().map(request => `${request.method} ${request.path}`)

function createWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

const sampleSources = [
  {
    source_id: 901,
    thread_id: 4,
    external_identity_id: 77,
    provider_volume_id: '4000-77',
    provider_title: 'X-Men',
    provider_publisher: 'Marvel',
    provider_start_year: 1963,
    provider_issue_count: 12,
    enabled: true,
    last_synced_at: '2026-10-17T05:00:00Z',
  },
  {
    source_id: 902,
    thread_id: 5,
    external_identity_id: 78,
    provider_volume_id: '4000-78',
    provider_title: 'Incredible Hulk',
    provider_publisher: 'Marvel',
    provider_start_year: 1962,
    provider_issue_count: 10,
    enabled: false,
    last_synced_at: null,
  },
]

beforeEach(() => {
  updateAnswer = () => ({ data: { ...sampleSources[0], enabled: false } })
  ledger = installNetworkLedger(api, {
    handlers: {
      [LIST]: () => ({ data: sampleSources }),
      [UPDATE]: () => updateAnswer(),
    },
  })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('useReleaseSources', () => {

  it('fetches release sources when planId is provided', async () => {
    const { result } = renderHook(() => useReleaseSources(12), { wrapper: createWrapper() })
    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(sent()).toEqual([LIST])
    expect(result.current.data).toEqual(sampleSources)
  })

  it('does not fetch when planId is null', () => {
    const { result } = renderHook(() => useReleaseSources(null), { wrapper: createWrapper() })
    expect(result.current.data).toBeUndefined()
    expect(ledger.requests()).toEqual([])
  })
})

describe('useEnableReleaseSource', () => {
  it('mutates with correct parameters', async () => {
    const adapter = api.defaults.adapter
    if (typeof adapter !== 'function') throw new Error('Expected the network ledger adapter')
    const bodies: unknown[] = []
    api.defaults.adapter = config => {
      if (config.method === 'patch') bodies.push(config.data)
      return adapter(config)
    }
    const { result } = renderHook(() => useEnableReleaseSource(), { wrapper: createWrapper() })
    result.current.mutate({ sourceId: 901, enabled: false })
    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    // The app client fetches a CSRF token before its first write; only the PATCH is asserted.
    expect(sent().filter(key => key === UPDATE)).toEqual([UPDATE])
    expect(bodies).toEqual([JSON.stringify({ enabled: false })])
    expect(result.current.data).toEqual({ ...sampleSources[0], enabled: false })
  })

  it('handles mutation error', async () => {
    updateAnswer = () => ({ status: 500 })
    const { result } = renderHook(() => useEnableReleaseSource(), { wrapper: createWrapper() })
    result.current.mutate({ sourceId: 901, enabled: false })
    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.error?.message).toBe('Request failed with status code 500')
  })

  it('uses injected api dependency when provided', async () => {
    const customApi = { updateReleaseSourceEnabled: vi.fn().mockResolvedValue({ ...sampleSources[0], enabled: true }) }
    const { result } = renderHook(() => useEnableReleaseSource({ api: customApi }), { wrapper: createWrapper() })
    result.current.mutate({ sourceId: 902, enabled: true })
    await waitFor(() => expect(result.current.isSuccess).toBe(true))
    expect(customApi.updateReleaseSourceEnabled).toHaveBeenCalledWith(902, true)
    expect(ledger.requests()).toEqual([])
  })
})
