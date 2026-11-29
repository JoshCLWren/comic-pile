import { type ReactNode } from 'react'
import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useSnooze } from '../hooks/useSnooze'
import { ROLL_BOOTSTRAP_RECONCILED_EVENT } from '../hooks/rollMutationReconciliation'
import { queryKeys } from '../query/queryKeys'
import type { RollBootstrapResponse } from '../types/rollBootstrap'

let client: QueryClient

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

function makeSnoozeApi() {
  return { snooze: vi.fn() }
}

function makeProtectedApi() {
  return { rate: vi.fn(), snooze: vi.fn(), skip: vi.fn(), bootstrap: vi.fn() }
}

function makeBootstrapApi() {
  return { get: vi.fn(), switchPrerequisite: vi.fn() }
}

const snoozeApi = makeSnoozeApi()
const protectedRollMutationApi = makeProtectedApi()
const rollBootstrapApi = makeBootstrapApi()
const invalidateRollResourcesAfterSnooze = vi.fn()
const cacheEffects = {
  applyRatedThreadCache: vi.fn(),
  invalidateRollResourcesAfterSnooze,
}
const deps = { snoozeApi, protectedApi: protectedRollMutationApi, bootstrapApi: rollBootstrapApi, cacheEffects }

function renderSnooze() {
  return renderHook(() => useSnooze(deps), { wrapper })
}

const bootstrapState = (
  pendingThreadId: number | null,
  sessionId = 1,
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
  snoozed_threads: pendingThreadId === null
    ? [{ id: 7, title: 'Doom Patrol', format: 'series' }]
    : [],
  snoozed_count: pendingThreadId === null ? 1 : 0,
})

/** The committed Roll Again: d6 -> d8 with series 9 as the new offer. */
const committedSnooze = {
  current_die: 8,
  pending_thread_id: 9,
  reading_mode_suggested: false,
  correction: null,
}

describe('snooze hooks', () => {
  beforeEach(() => {
    client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
    vi.clearAllMocks()
    globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
    invalidateRollResourcesAfterSnooze.mockReset()
    protectedRollMutationApi.snooze.mockResolvedValue(committedSnooze)
    rollBootstrapApi.get.mockResolvedValue(bootstrapState(null))
  })

  it('snoozes and publishes authoritative Roll state', async () => {
    const reconciled = vi.fn()
    window.addEventListener(ROLL_BOOTSTRAP_RECONCILED_EVENT, reconciled)

    try {
      const snooze = renderSnooze()
      await act(async () => await snooze.result.current.mutate(7))

      expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
      expect(protectedRollMutationApi.snooze).toHaveBeenCalledWith(7)
      expect(rollBootstrapApi.get).toHaveBeenCalledTimes(1)
      expect(reconciled).toHaveBeenCalledTimes(1)
      expect(invalidateRollResourcesAfterSnooze).toHaveBeenCalledWith(client)
      expect(snooze.result.current.isError).toBe(false)
    } finally {
      window.removeEventListener(ROLL_BOOTSTRAP_RECONCILED_EVENT, reconciled)
    }
  })

  it('shares one in-flight snooze request across repeated submissions', async () => {
    let resolveRequest: (() => void) | undefined
    protectedRollMutationApi.snooze.mockReturnValue(new Promise((resolve) => {
      resolveRequest = () => resolve(committedSnooze)
    }))

    const snooze = renderSnooze()
    let firstRequest: Promise<unknown> | undefined
    let secondRequest: Promise<unknown> | undefined

    act(() => {
      firstRequest = snooze.result.current.mutate(7)
      secondRequest = snooze.result.current.mutate(7)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(snooze.result.current.isPending).toBe(true)

    await act(async () => {
      resolveRequest?.()
      await Promise.all([firstRequest, secondRequest])
    })

    expect(rollBootstrapApi.get).toHaveBeenCalledTimes(1)
    expect(snooze.result.current.isPending).toBe(false)
    expect(snooze.result.current.isError).toBe(false)
  })

  it('retries a failed post-snooze refresh once and publishes authoritative state', async () => {
    const refreshFailure = new Error('bootstrap unavailable')
    rollBootstrapApi.get
      .mockRejectedValueOnce(refreshFailure)
      .mockResolvedValueOnce(bootstrapState(null, 20))
    const reconciled = vi.fn()
    window.addEventListener(ROLL_BOOTSTRAP_RECONCILED_EVENT, reconciled)

    try {
      const snooze = renderSnooze()
      await act(async () => await snooze.result.current.mutate(7))

      expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
      expect(rollBootstrapApi.get).toHaveBeenCalledTimes(2)
      expect(reconciled).toHaveBeenCalledTimes(1)
      expect(snooze.result.current.isError).toBe(false)
      expect(snooze.result.current.hasRefreshError).toBe(false)
    } finally {
      window.removeEventListener(ROLL_BOOTSTRAP_RECONCILED_EVENT, reconciled)
    }
  })

  it('exposes exhausted refresh recovery and retries without repeating the snooze', async () => {
    const refreshFailure = new Error('bootstrap unavailable')
    rollBootstrapApi.get.mockRejectedValue(refreshFailure)
    const snooze = renderSnooze()

    await act(async () => await snooze.result.current.mutate(7))

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(rollBootstrapApi.get).toHaveBeenCalledTimes(2)
    expect(snooze.result.current.isError).toBe(false)
    expect(snooze.result.current.hasRefreshError).toBe(true)
    expect(snooze.result.current.refreshError).toBe(refreshFailure)

    rollBootstrapApi.get.mockResolvedValue(bootstrapState(null, 20))
    await act(async () => {
      await expect(snooze.result.current.retryRefresh()).resolves.toBe(true)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(rollBootstrapApi.get).toHaveBeenCalledTimes(3)
    expect(snooze.result.current.hasRefreshError).toBe(false)
    expect(snooze.result.current.isPending).toBe(false)
  })

  it('blocks duplicate snooze submission while an explicit refresh retry is pending', async () => {
    const refreshFailure = new Error('bootstrap unavailable')
    rollBootstrapApi.get.mockRejectedValue(refreshFailure)
    const snooze = renderSnooze()

    await act(async () => await snooze.result.current.mutate(7))

    let resolveRefresh: ((value: RollBootstrapResponse) => void) | undefined
    rollBootstrapApi.get.mockReturnValue(new Promise((resolve) => {
      resolveRefresh = resolve
    }))

    let retryRequest: Promise<boolean> | undefined
    let duplicateRequest: Promise<unknown> | undefined
    act(() => {
      retryRequest = snooze.result.current.retryRefresh()
      duplicateRequest = snooze.result.current.mutate(7)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(snooze.result.current.isPending).toBe(true)

    await act(async () => {
      resolveRefresh?.(bootstrapState(null, 20))
      await Promise.all([retryRequest, duplicateRequest])
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(snooze.result.current.isPending).toBe(false)
    expect(snooze.result.current.hasRefreshError).toBe(false)
  })

  it('replays the same offer key once when the committed response was lost (#6029)', async () => {
    const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), {
      code: 'ECONNABORTED',
    })
    // The server committed the snooze; only the response was lost. The offer
    // client keeps the unanswered key, so the replay returns the stored offer.
    protectedRollMutationApi.snooze
      .mockRejectedValueOnce(timeout)
      .mockResolvedValueOnce(committedSnooze)
    rollBootstrapApi.get.mockResolvedValue(bootstrapState(9, 20))

    const snooze = renderSnooze()
    let outcome: Awaited<ReturnType<typeof snooze.result.current.mutate>> | undefined
    await act(async () => {
      outcome = await snooze.result.current.mutate(7)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(2)
    expect(outcome?.response).toEqual(committedSnooze)
    expect(outcome?.refreshed).toBe(true)
    expect(rollBootstrapApi.get).toHaveBeenCalledTimes(1)
    expect(invalidateRollResourcesAfterSnooze).toHaveBeenCalledTimes(1)
    expect(client.getQueryData(queryKeys.roll.dieState())).toMatchObject({ die: 8 })
    expect(snooze.result.current.isError).toBe(false)
  })

  it('reconciles a committed snooze when the replay is also lost (#6029)', async () => {
    const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), {
      code: 'ECONNABORTED',
    })
    protectedRollMutationApi.snooze.mockRejectedValue(timeout)
    rollBootstrapApi.get
      .mockResolvedValueOnce(bootstrapState(9))
      .mockResolvedValueOnce(bootstrapState(null))

    const snooze = renderSnooze()
    let outcome: Awaited<ReturnType<typeof snooze.result.current.mutate>> | undefined
    await act(async () => {
      outcome = await snooze.result.current.mutate(7)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(2)
    expect(rollBootstrapApi.get).toHaveBeenCalledTimes(2)
    expect(globalThis.document.cookie).toContain('%5B7%5D')
    expect(outcome).toEqual({ response: undefined, refreshed: true, refreshError: null })
    expect(snooze.result.current.isError).toBe(false)
  })

  it('surfaces the original failure when reconciliation still shows the passed series pending', async () => {
    const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), {
      code: 'ECONNABORTED',
    })
    protectedRollMutationApi.snooze.mockRejectedValue(timeout)
    rollBootstrapApi.get.mockResolvedValue(bootstrapState(7))

    const snooze = renderSnooze()
    await act(async () => {
      await expect(snooze.result.current.mutate(7)).rejects.toBe(timeout)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(2)
    expect(rollBootstrapApi.get).toHaveBeenCalledTimes(1)
    expect(globalThis.document.cookie).not.toContain('%5B7%5D')
    expect(snooze.result.current.isError).toBe(true)
  })

  it('reports a failed scoped refresh instead of a fresh die and pool (#6029)', async () => {
    const scopedFailure = new Error('die-state unavailable')
    invalidateRollResourcesAfterSnooze.mockRejectedValue(scopedFailure)

    const snooze = renderSnooze()
    let outcome: Awaited<ReturnType<typeof snooze.result.current.mutate>> | undefined
    await act(async () => {
      outcome = await snooze.result.current.mutate(7)
    })

    expect(outcome?.refreshed).toBe(false)
    expect(outcome?.refreshError).toBe(scopedFailure)
    expect(snooze.result.current.hasRefreshError).toBe(true)
    // The committed die is still shown, never a fabricated d6.
    expect(client.getQueryData(queryKeys.roll.dieState())).toMatchObject({ die: 8 })

    // The refresh-only retry refetches the scoped reads, not the snooze.
    invalidateRollResourcesAfterSnooze.mockResolvedValue(undefined)
    await act(async () => {
      await expect(snooze.result.current.retryRefresh()).resolves.toBe(true)
    })
    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(invalidateRollResourcesAfterSnooze).toHaveBeenCalledTimes(3)
    expect(snooze.result.current.hasRefreshError).toBe(false)
  })

  it('tracks and rethrows ordinary failures', async () => {
    protectedRollMutationApi.snooze.mockRejectedValueOnce(new Error('snooze failed'))
    const snooze = renderSnooze()
    await act(async () => await expect(snooze.result.current.mutate(7)).rejects.toThrow('snooze failed'))
    await waitFor(() => expect(snooze.result.current.isError).toBe(true))

    expect(invalidateRollResourcesAfterSnooze).not.toHaveBeenCalled()
  })

  it('handles "No pending thread to snooze" error like other errors', async () => {
    const error = new Error('No pending thread to snooze. Please roll the dice first.')
    protectedRollMutationApi.snooze.mockRejectedValueOnce(error)

    const snooze = renderSnooze()
    await act(async () => {
      await expect(snooze.result.current.mutate(7)).rejects.toThrow('No pending thread to snooze')
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(rollBootstrapApi.get).not.toHaveBeenCalled()
    expect(snooze.result.current.isError).toBe(true)
  })
})
