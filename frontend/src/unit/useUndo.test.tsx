import { type ReactNode } from 'react'
import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { useSnapshots, useUndo } from '../hooks/useUndo'
import api from '../services/api'
import { installNetworkLedger, type LedgerResponse, type NetworkLedger } from '../test/network-budget/requestLedger'

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

const RESTORE = 'POST /api/v2/undo/5/snapshots/2/restore'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let restoreAnswer: () => LedgerResponse | Promise<LedgerResponse>

/** Undo restore requests the hook sent. */
const restores = () => ledger.requests().filter(request => `${request.method} ${request.path}` === RESTORE)

beforeEach(() => {
  restoreAnswer = () => ({ status: 204 })
  ledger = installNetworkLedger(api, {
    handlers: {
      // The snapshot list fixture carries only the field this test asserts.
      'GET /api/v2/undo/5/snapshots': () => ({ data: [{ id: 1 }] }),
      [RESTORE]: () => restoreAnswer(),
    },
  })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

it('loads undo snapshots', async () => {
  const { result } = renderHook(() => useSnapshots(5), { wrapper })

  await waitFor(() => expect(result.current.data).toEqual([{ id: 1 }]))
  expect(ledger.requests().map(request => `${request.method} ${request.path}`)).toEqual(['GET /api/v2/undo/5/snapshots'])
})

it('undoes snapshot', async () => {
  const { result } = renderHook(() => useUndo(), { wrapper })

  await act(async () => {
    await result.current.mutate({ sessionId: 5, snapshotId: 2 })
  })

  expect(restores()).toHaveLength(1)
})

// #3265: two clicks in the same frame must not log duplicate undo events.
it('ignores a second undo while one is already in flight', async () => {
  let release!: () => void
  restoreAnswer = () => new Promise<LedgerResponse>((resolve) => {
    release = () => resolve({ status: 204 })
  })

  const { result } = renderHook(() => useUndo(), { wrapper })

  let first!: Promise<void>
  let second!: Promise<void>
  act(() => {
    first = result.current.mutate({ sessionId: 5, snapshotId: 2 })
    second = result.current.mutate({ sessionId: 5, snapshotId: 2 })
  })
  await waitFor(() => expect(restores()).toHaveLength(1))
  await act(async () => {
    release()
    await first
    await second
  })

  expect(restores()).toHaveLength(1)
})
