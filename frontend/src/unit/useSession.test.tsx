import { renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, expect, it } from 'vitest'
import type { ReactNode } from 'react'
import { useSessionDetails, useSessionSnapshots } from '../hooks/useSession'
import api from '../services/api'
import { ToastProvider } from '../contexts/ToastProvider'
import { installNetworkLedger, type LedgerResponse, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let detailsAnswer: () => LedgerResponse
let snapshotsAnswer: () => LedgerResponse

function renderWithProvider<T>(hook: () => T): { result: { current: T } } {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return renderHook(hook, {
    wrapper: ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>
        <ToastProvider>{children}</ToastProvider>
      </QueryClientProvider>
    ),
  })
}

/** Session requests the hooks sent, as `METHOD path`. */
const sent = () => ledger.requests().map(request => `${request.method} ${request.path}`)

beforeEach(() => {
  // The fixtures carry only the fields these tests assert.
  detailsAnswer = () => ({ data: { session_id: 3 } })
  snapshotsAnswer = () => ({ data: { snapshots: [] } })
  ledger = installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/readingSessions/3/details': () => detailsAnswer(),
      'GET /api/v2/readingSessions/3/snapshots': () => snapshotsAnswer(),
      'GET /api/v2/readingSessions/8/details': () => detailsAnswer(),
      'GET /api/v2/readingSessions/8/snapshots': () => snapshotsAnswer(),
      'GET /api/v2/readingSessions/12/details': () => detailsAnswer(),
      'GET /api/v2/readingSessions/12/snapshots': () => snapshotsAnswer(),
    },
  })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

it('loads session details and snapshots', async () => {
  const { result: detailsResult } = renderWithProvider(() => useSessionDetails(3))
  const { result: snapshotsResult } = renderWithProvider(() => useSessionSnapshots(3))

  await waitFor(() => expect(detailsResult.current.data).toEqual({ session_id: 3 }))
  await waitFor(() => expect(snapshotsResult.current.data).toEqual({ snapshots: [] }))
  expect(sent().sort()).toEqual(['GET /api/v2/readingSessions/3/details', 'GET /api/v2/readingSessions/3/snapshots'])
  expect(ledger.unhandled()).toEqual([])
})

it('handles empty ids and non-Error failures', async () => {
  const emptyDetails = renderWithProvider(() => useSessionDetails(null))
  const emptySnapshots = renderWithProvider(() => useSessionSnapshots(undefined))
  expect(emptyDetails.result.current.isPending).toBe(false)
  expect(emptySnapshots.result.current.isPending).toBe(false)
  expect(ledger.requests()).toEqual([])

  detailsAnswer = () => {
    // A transport that rejects with a bare string exercises the non-Error fallback.
    throw 'details failed'
  }
  const details = renderWithProvider(() => useSessionDetails(8))
  await waitFor(() => expect(details.result.current.error?.message).toBe('Failed to fetch session details'))
  snapshotsAnswer = () => {
    throw 'snapshots failed'
  }
  const snapshots = renderWithProvider(() => useSessionSnapshots(8))
  await waitFor(() => expect(snapshots.result.current.error?.message).toBe('Failed to fetch session snapshots'))
})

it('preserves Error instances from detail and snapshot requests', async () => {
  detailsAnswer = () => ({ status: 503 })
  snapshotsAnswer = () => ({ status: 502 })
  const details = renderWithProvider(() => useSessionDetails(12))
  const snapshots = renderWithProvider(() => useSessionSnapshots(12))
  await waitFor(() => expect(details.result.current.error?.message).toBe('Request failed with status code 503'))
  await waitFor(() => expect(snapshots.result.current.error?.message).toBe('Request failed with status code 502'))
})
