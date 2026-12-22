import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { act, renderHook, screen } from '../test/renderWithQueryClient'
import { QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { ToastProvider } from '../contexts/ToastProvider'
import { useQueueRestore } from '../pages/QueuePage/useQueueRestore'
import api from '../services/api'
import { queryClient } from '../query/queryClient'
import type { BulkQueueRestoreResponse } from '../types'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const RESTORE_THREAD = 'POST /api/v2/queue-exclusions/restore'
const RESTORE_GROUP = 'POST /api/v2/queue-exclusion-groups/11/restore'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let restoreAnswer: LedgerResponse

function wrapper({ children }: { children: ReactNode }) {
  return (
    <QueryClientProvider client={queryClient}>
      <ToastProvider>{children}</ToastProvider>
    </QueryClientProvider>
  )
}

/** The restore writes that reached the server, in order. */
function restoreRequests(): string[] {
  return ledger
    .requests()
    .map(request => `${request.method} ${request.path}`)
    .filter(request => request === RESTORE_THREAD || request === RESTORE_GROUP)
}

beforeEach(() => {
  queryClient.clear()
  const restored: BulkQueueRestoreResponse = { restored_thread_ids: [7] }
  restoreAnswer = { data: restored }
  ledger = installNetworkLedger(api, {
    handlers: {
      [RESTORE_THREAD]: () => restoreAnswer,
      [RESTORE_GROUP]: () => restoreAnswer,
    },
  })
})

afterEach(() => {
  // Restore the shared adapter before asserting so a failed assertion cannot
  // leak the ledger into later tests in this file.
  api.defaults.adapter = originalAdapter
  queryClient.clear()
  expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
})

describe('useQueueRestore', () => {
  it('restores the series and clears any previous error', async () => {
    const { result } = renderHook(() => useQueueRestore(), { wrapper })

    await act(async () => {
      await result.current.handleRestore(7)
    })

    expect(restoreRequests()).toEqual([RESTORE_THREAD])
    expect(result.current.restoreError).toBeNull()
    expect(result.current.isRestoring).toBe(false)
  })

  it('surfaces an inline error when restore fails', async () => {
    restoreAnswer = { status: 503, data: { detail: 'unavailable' } }
    const { result } = renderHook(() => useQueueRestore(), { wrapper })

    await act(async () => {
      await result.current.handleRestore(7)
    })

    expect(restoreRequests()).toEqual([RESTORE_THREAD])
    expect(result.current.restoreError).toBe(
      'Could not restore that series to the queue. Check your connection and try again.',
    )
  })

  it('announces a single restore at the top of the queue with a toast (#7726)', async () => {
    const { result } = renderHook(() => useQueueRestore(), { wrapper })

    await act(async () => {
      await result.current.handleRestore(7, 'East of West')
    })

    expect(restoreRequests()).toEqual([RESTORE_THREAD])
    expect(screen.getByTestId('toast-notification')).toHaveTextContent(
      'Restored "East of West" at the top of the queue.',
    )
  })

  it('restores an exclusion group and clears any previous error', async () => {
    const { result } = renderHook(() => useQueueRestore(), { wrapper })

    await act(async () => {
      await result.current.handleRestoreGroup(11)
    })

    expect(restoreRequests()).toEqual([RESTORE_GROUP])
    expect(result.current.restoreError).toBeNull()
    expect(screen.getByTestId('toast-notification')).toHaveTextContent(
      'Restored the removed group at the top of the queue.',
    )
  })
})
