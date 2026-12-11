import { type ReactNode } from 'react'
import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useSnooze } from '../hooks/useSnooze'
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
): RollBootstrapResponse => ({
  user_id: 1,
  pending_thread_id: pendingThreadId,
  last_rolled_result: pendingThreadId === null ? null : 1,
  active_thread: null,
  roll_pool: [],
  snoozed_threads: pendingThreadId === null
    ? [{ id: 7, title: 'Doom Patrol' }]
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

  it('snoozes once and refreshes scoped resources without a bootstrap GET', async () => {
    const snooze = renderSnooze()
    await act(async () => await snooze.result.current.mutate(7))

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(protectedRollMutationApi.snooze).toHaveBeenCalledWith(7)
    expect(rollBootstrapApi.get).not.toHaveBeenCalled()
    expect(invalidateRollResourcesAfterSnooze).toHaveBeenCalledWith(client)
    expect(snooze.result.current.isError).toBe(false)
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

    expect(rollBootstrapApi.get).not.toHaveBeenCalled()
    expect(invalidateRollResourcesAfterSnooze).toHaveBeenCalledTimes(1)
    expect(snooze.result.current.isPending).toBe(false)
    expect(snooze.result.current.isError).toBe(false)
  })

  it('retries a failed scoped refresh once without repeating the snooze', async () => {
    const refreshFailure = new Error('die-state unavailable')
    invalidateRollResourcesAfterSnooze
      .mockRejectedValueOnce(refreshFailure)
      .mockResolvedValueOnce(undefined)

    const snooze = renderSnooze()
    await act(async () => await snooze.result.current.mutate(7))

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(invalidateRollResourcesAfterSnooze).toHaveBeenCalledTimes(2)
    expect(rollBootstrapApi.get).not.toHaveBeenCalled()
    expect(snooze.result.current.isError).toBe(false)
    expect(snooze.result.current.hasRefreshError).toBe(false)
  })

  it('exposes exhausted refresh recovery and retries without repeating the snooze', async () => {
    const refreshFailure = new Error('die-state unavailable')
    invalidateRollResourcesAfterSnooze.mockRejectedValue(refreshFailure)
    const snooze = renderSnooze()

    await act(async () => await snooze.result.current.mutate(7))

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(invalidateRollResourcesAfterSnooze).toHaveBeenCalledTimes(2)
    expect(snooze.result.current.isError).toBe(false)
    expect(snooze.result.current.hasRefreshError).toBe(true)
    expect(snooze.result.current.refreshError).toBe(refreshFailure)

    invalidateRollResourcesAfterSnooze.mockResolvedValue(undefined)
    await act(async () => {
      await expect(snooze.result.current.retryRefresh()).resolves.toBe(true)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(invalidateRollResourcesAfterSnooze).toHaveBeenCalledTimes(3)
    expect(snooze.result.current.hasRefreshError).toBe(false)
    expect(snooze.result.current.isPending).toBe(false)
  })

  it('blocks duplicate snooze submission while an explicit refresh retry is pending', async () => {
    const refreshFailure = new Error('die-state unavailable')
    invalidateRollResourcesAfterSnooze.mockRejectedValue(refreshFailure)
    const snooze = renderSnooze()

    await act(async () => await snooze.result.current.mutate(7))

    let resolveRefresh: (() => void) | undefined
    invalidateRollResourcesAfterSnooze.mockReturnValue(new Promise((resolve) => {
      resolveRefresh = () => resolve(undefined)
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
      resolveRefresh?.()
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

    const snooze = renderSnooze()
    let outcome: Awaited<ReturnType<typeof snooze.result.current.mutate>> | undefined
    await act(async () => {
      outcome = await snooze.result.current.mutate(7)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(2)
    expect(outcome?.response).toEqual(committedSnooze)
    expect(outcome?.refreshed).toBe(true)
    expect(rollBootstrapApi.get).not.toHaveBeenCalled()
    expect(invalidateRollResourcesAfterSnooze).toHaveBeenCalledTimes(1)
    expect(client.getQueryData(queryKeys.roll.dieState())).toMatchObject({ die: 8 })
    expect(snooze.result.current.isError).toBe(false)
  })

  function loseBothSnoozeResponses(nextRollThreadId: number | null) {
    const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), {
      code: 'ECONNABORTED',
    })
    protectedRollMutationApi.snooze.mockRejectedValue(timeout)
    const priorRoll = { thread_id: 7, issue_id: 70, issue_number: '1', result: 3, die: 6, rolled_at: '2026-12-11T10:00:00.000Z' }
    client.setQueryData(queryKeys.roll.dieState(), { die: 6, ladder: [4, 6, 8], default_die: 6, last_roll: priorRoll })
    vi.spyOn(client, 'invalidateQueries').mockImplementation(async (filters) => {
      if (nextRollThreadId !== null && filters?.queryKey?.[1] === 'die-state') {
        client.setQueryData(queryKeys.roll.dieState(), {
          die: 8,
          ladder: [4, 6, 8],
          default_die: 6,
          last_roll: { ...priorRoll, thread_id: nextRollThreadId, rolled_at: '2026-12-11T10:05:00.000Z' },
        })
      }
    })
    return timeout
  }

  it('reconciles a doubly-lost snooze from scoped resources, never bootstrap (#6029)', async () => {
    loseBothSnoozeResponses(9)

    const snooze = renderSnooze()
    let outcome: Awaited<ReturnType<typeof snooze.result.current.mutate>> | undefined
    await act(async () => {
      outcome = await snooze.result.current.mutate(7)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(2)
    expect(rollBootstrapApi.get).not.toHaveBeenCalled()
    expect(globalThis.document.cookie).toContain('%5B7%5D')
    expect(outcome).toEqual({ response: undefined, refreshed: true, refreshError: null })
    expect(snooze.result.current.isError).toBe(false)
  })

  it('keeps a doubly-lost snooze unresolved without a newer roll event', async () => {
    const timeout = loseBothSnoozeResponses(null)

    const snooze = renderSnooze()
    await act(async () => {
      await expect(snooze.result.current.mutate(7)).rejects.toBe(timeout)
    })

    expect(rollBootstrapApi.get).not.toHaveBeenCalled()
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
