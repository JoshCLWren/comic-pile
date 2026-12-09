import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { QueryClientProvider } from '@tanstack/react-query'
import { ToastProvider } from '../contexts/ToastProvider'
import { cast } from '../utils/cast'
import {
  isAmbiguousNetworkFailure,
  publishRollBootstrap,
  reconcileAmbiguousRollMutation,
  reconcileAmbiguousRollOffer,
  seedRollPendingSelectionFromBootstrap,
  ROLL_BOOTSTRAP_RECONCILED_EVENT,
} from '../hooks/rollMutationReconciliation'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { rollBootstrapApi } from '../services/rollBootstrapApi'
import { readRollSnoozes } from '../services/api-roll'
import { readRollPendingSelection } from '../state/rollPendingSelection'
import { queryClient } from '../query/queryClient'
import type { RollBootstrapResponse } from '../types/rollBootstrap'

vi.mock('../services/rollBootstrapApi', () => ({
  rollBootstrapApi: {
    get: vi.fn(),
  },
}))

const mockedBootstrap = vi.mocked(rollBootstrapApi.get)
const wrapper = ({ children }: { children: React.ReactNode }) => (
  <QueryClientProvider client={queryClient}>
    <ToastProvider>{children}</ToastProvider>
  </QueryClientProvider>
)

const bootstrapState = (
  sessionId: number,
  pendingThreadId: number | null,
): RollBootstrapResponse => ({
  session_id: sessionId,
  user_id: 1,
  pending_thread_id: pendingThreadId,
  last_rolled_result: pendingThreadId === null ? null : 1,
  session_mode: {
    active_bandwidth: null,
    predicted_bandwidth: null,
    bandwidth_confidence: null,
    bandwidth_source: null,
    bandwidth_version: null,
    active_intent: null,
    predicted_intent: null,
    intent_confidence: null,
    intent_source: null,
    intent_version: null,
    session_mode_correction_guidance: null,
  },
  active_thread: null,
  roll_pool: [],
  snoozed_threads: [],
  snoozed_count: 0,
})

beforeEach(() => {
  mockedBootstrap.mockReset()
  localStorage.clear()
  globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
})

describe('Roll mutation reconciliation', () => {
  it('classifies only response-less timeout and network failures as ambiguous', () => {
    expect(isAmbiguousNetworkFailure(null)).toBe(false)
    expect(isAmbiguousNetworkFailure('timeout')).toBe(false)
    expect(isAmbiguousNetworkFailure({ response: { status: 500 }, code: 'ECONNABORTED' })).toBe(false)
    expect(isAmbiguousNetworkFailure({ code: 'ECONNABORTED' })).toBe(true)
    expect(isAmbiguousNetworkFailure({ code: 'ETIMEDOUT' })).toBe(true)
    expect(isAmbiguousNetworkFailure(new Error('request timeout'))).toBe(true)
    expect(isAmbiguousNetworkFailure(new Error('Network Error'))).toBe(true)
    expect(isAmbiguousNetworkFailure(new Error('ordinary failure'))).toBe(false)
  })

  it('distinguishes committed and still-pending mutations with and without an expected thread', async () => {
    mockedBootstrap
      .mockResolvedValueOnce(bootstrapState(12, null))
      .mockResolvedValueOnce(bootstrapState(12, 7))
      .mockResolvedValueOnce(bootstrapState(12, 7))
      .mockResolvedValueOnce(bootstrapState(12, 9))
      .mockResolvedValueOnce({
        ...bootstrapState(12, null),
        pending_thread_id: cast<number>('invalid'),
      })

    await expect(reconcileAmbiguousRollMutation()).resolves.toMatchObject({ committed: true })
    await expect(reconcileAmbiguousRollMutation()).resolves.toMatchObject({ committed: false })
    await expect(reconcileAmbiguousRollMutation(7)).resolves.toMatchObject({ committed: false })
    await expect(reconcileAmbiguousRollMutation(7)).resolves.toMatchObject({ committed: true })
    await expect(reconcileAmbiguousRollMutation()).resolves.toMatchObject({ committed: true })
    expect(mockedBootstrap).toHaveBeenCalledTimes(5)
  })

  it('records the passed snooze before republishing a committed replacement pool', async () => {
    const onCommitted = vi.fn()
    mockedBootstrap
      .mockResolvedValueOnce(bootstrapState(12, 9))
      .mockResolvedValueOnce(bootstrapState(12, 9))

    const recovered = await reconcileAmbiguousRollOffer(7, rollBootstrapApi, onCommitted)

    expect(recovered.committed).toBe(true)
    expect(onCommitted).toHaveBeenCalledTimes(1)
    expect(readRollSnoozes()).toEqual([7])
    expect(mockedBootstrap).toHaveBeenCalledTimes(2)
  })

  it('does not invent a snooze when the passed series is still pending', async () => {
    const onCommitted = vi.fn()
    mockedBootstrap.mockResolvedValue(bootstrapState(12, 7))

    const recovered = await reconcileAmbiguousRollOffer(7, rollBootstrapApi, onCommitted)

    expect(recovered.committed).toBe(false)
    expect(onCommitted).not.toHaveBeenCalled()
    expect(readRollSnoozes()).toEqual([])
    expect(mockedBootstrap).toHaveBeenCalledTimes(1)
  })

  describe('seedRollPendingSelectionFromBootstrap', () => {
    it('seeds the browser pending selection from a bootstrap payload that names a pending thread', () => {
      const bootstrap = {
        ...bootstrapState(12, 7),
        roll_pool: [{ id: 7, title: 'Saga' }],
      }
      const seeded = seedRollPendingSelectionFromBootstrap(
        1,
        7,
        null,
        bootstrap.roll_pool,
        bootstrap.last_rolled_result,
      )

      expect(seeded).toMatchObject({ threadId: 7, title: 'Saga', issueId: null })
      expect(readRollPendingSelection(1)).toMatchObject({ threadId: 7, title: 'Saga' })
    })

    it('returns null and writes nothing when the bootstrap names no pending thread', () => {
      const seeded = seedRollPendingSelectionFromBootstrap(1, null, null, [], null)
      expect(seeded).toBeNull()
      expect(readRollPendingSelection(1)).toBeNull()
    })
  })

  it('does not publish when the browser CustomEvent API is unavailable', () => {
    const reconciled = vi.fn()
    window.addEventListener(ROLL_BOOTSTRAP_RECONCILED_EVENT, reconciled)
    vi.stubGlobal('CustomEvent', undefined)

    try {
      publishRollBootstrap(bootstrapState(8, null))
      expect(reconciled).not.toHaveBeenCalled()
    } finally {
      vi.unstubAllGlobals()
      window.removeEventListener(ROLL_BOOTSTRAP_RECONCILED_EVENT, reconciled)
    }
  })

  it('replaces mounted state and reuses it for the caller immediate refetch', async () => {
    const initial = bootstrapState(6, 7)
    const reconciled = bootstrapState(8, null)
    mockedBootstrap.mockResolvedValue(initial)

    const { result } = renderHook(() => useRollBootstrap(), { wrapper })
    await waitFor(() => expect(result.current.data).toBe(initial))

    act(() => {
      window.dispatchEvent(new Event(ROLL_BOOTSTRAP_RECONCILED_EVENT))
    })
    expect(result.current.data).toBe(initial)

    act(() => {
      publishRollBootstrap(reconciled)
      publishRollBootstrap(reconciled)
    })

    let reused: RollBootstrapResponse | undefined
    await act(async () => {
      reused = await result.current.refetch()
    })

    expect(reused).toBe(reconciled)
    expect(mockedBootstrap).toHaveBeenCalledTimes(1)
    // React Query applies the reconciled cache value to the observer asynchronously
    // and structurally shares it, so compare by content.
    await waitFor(() => expect(result.current.data).toStrictEqual(reconciled))
    expect(result.current.data?.session_id).toBe(8)
    expect(result.current.data?.pending_thread_id).toBeNull()
    expect(result.current.isPending).toBe(false)
    expect(result.current.isError).toBe(false)
    expect(result.current.error).toBeNull()
  })

  it('expires reconciled reuse before a later independent refetch', async () => {
    const initial = bootstrapState(6, 7)
    const reconciled = bootstrapState(8, null)
    const later = bootstrapState(10, 9)
    mockedBootstrap.mockResolvedValueOnce(initial).mockResolvedValueOnce(later)

    const { result } = renderHook(() => useRollBootstrap(), { wrapper })
    await waitFor(() => expect(result.current.data).toBe(initial))

    vi.useFakeTimers()
    try {
      act(() => {
        publishRollBootstrap(reconciled)
      })
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0)
      })

      let refreshed: RollBootstrapResponse | undefined
      await act(async () => {
        refreshed = await result.current.refetch()
      })

      // React Query structurally shares data, so compare by content rather than
      // reference. Flush the refetch's observer update before asserting it.
      expect(refreshed).toStrictEqual(later)
      expect(mockedBootstrap).toHaveBeenCalledTimes(2)
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0)
      })
      expect(result.current.data).toStrictEqual(later)
    } finally {
      vi.useRealTimers()
    }
  })

  it('clears a pending reconciliation expiry when the hook unmounts', async () => {
    const initial = bootstrapState(6, 7)
    mockedBootstrap.mockResolvedValue(initial)

    const { result, unmount } = renderHook(() => useRollBootstrap(), { wrapper })
    await waitFor(() => expect(result.current.data).toBe(initial))

    act(() => {
      publishRollBootstrap(bootstrapState(8, null))
    })
    expect(() => unmount()).not.toThrow()
  })
})
