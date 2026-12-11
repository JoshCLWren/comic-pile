import { act, renderHook } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useSnooze } from '../hooks/useSnooze'
import { ROLL_BOOTSTRAP_RECONCILED_EVENT } from '../hooks/rollMutationReconciliation'
import { invalidateRollResourcesAfterSnooze } from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import { isAmbiguousNetworkFailure, isAuthenticationMutationFailure, reconcileAmbiguousRollOffer, recoverProtectedRollMutation, refetchRollScopedResources } from '../hooks/rollMutationReconciliation'

vi.mock('../services/protectedRollMutationApi', () => ({ protectedRollMutationApi: { rate: vi.fn(), snooze: vi.fn(), bootstrap: vi.fn() } }))
vi.mock('../services/rollBootstrapApi', () => ({ rollBootstrapApi: { get: vi.fn() } }))
vi.mock('../query/cacheEffects', () => ({
  applyCommittedRollDie: vi.fn(),
  applyRecoveredRollOffer: vi.fn(),
  invalidateRollResourcesAfterSnooze: vi.fn(),
}))
vi.mock('../hooks/rollMutationReconciliation', async () => {
  const actual = await vi.importActual<typeof import('../hooks/rollMutationReconciliation')>('../hooks/rollMutationReconciliation')
  return {
    ...actual,
    isAmbiguousNetworkFailure: vi.fn(() => false),
    isAuthenticationMutationFailure: vi.fn(() => false),
    reconcileAmbiguousRollOffer: vi.fn(),
    recoverProtectedRollMutation: vi.fn(),
    refetchRollScopedResources: vi.fn(),
  }
})

let client: QueryClient

function wrapper({ children }: { children: React.ReactNode }) {
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}
const deps = { protectedApi: protectedRollMutationApi, cacheEffects: { invalidateRollResourcesAfterSnooze } }
function renderSnooze() { return renderHook(() => useSnooze(deps), { wrapper }) }

const committedSnooze = { current_die: 8, pending_thread_id: 9, reading_mode_suggested: false, correction: null }
const mockedInvalidate = vi.mocked(invalidateRollResourcesAfterSnooze)
const mockedRefetchScoped = vi.mocked(refetchRollScopedResources)
const mockedReconcileOffer = vi.mocked(reconcileAmbiguousRollOffer)
const mockedRecover = vi.mocked(recoverProtectedRollMutation)
const mockedIsAmbiguous = vi.mocked(isAmbiguousNetworkFailure)
const mockedIsAuth = vi.mocked(isAuthenticationMutationFailure)

describe('snooze hooks', () => {
  beforeEach(() => {
    client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
    vi.clearAllMocks()
    globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
    mockedInvalidate.mockResolvedValue(undefined)
    mockedRefetchScoped.mockResolvedValue(undefined)
    mockedIsAmbiguous.mockReturnValue(false)
    mockedIsAuth.mockReturnValue(false)
    vi.mocked(protectedRollMutationApi.snooze).mockResolvedValue(committedSnooze)
  })

  it('snoozes and refetches scoped resources (no bootstrap)', async () => {
    const snooze = renderSnooze()
    await act(async () => await snooze.result.current.mutate(7))

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(protectedRollMutationApi.snooze).toHaveBeenCalledWith(7)
    expect(mockedRefetchScoped).toHaveBeenCalledWith(client)
    expect(mockedInvalidate).toHaveBeenCalledWith(client)
    expect(snooze.result.current.isError).toBe(false)
  })

  it('shares one in-flight snooze request across repeated submissions', async () => {
    let resolveRequest: (() => void) | undefined
    // SAFETY: test controls resolution; returning a pending Promise matches the mocked snooze return shape.
    vi.mocked(protectedRollMutationApi.snooze).mockReturnValue(new Promise((resolve) => {
      resolveRequest = () => resolve(committedSnooze)
    }) as never)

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

    expect(mockedRefetchScoped).toHaveBeenCalledTimes(1)
    expect(snooze.result.current.isPending).toBe(false)
    expect(snooze.result.current.isError).toBe(false)
  })

  it('retries a failed post-snooze scoped refresh once', async () => {
    const refreshFailure = new Error('refresh unavailable')
    mockedRefetchScoped
      .mockRejectedValueOnce(refreshFailure)
      .mockResolvedValueOnce(undefined)

    const snooze = renderSnooze()
    await act(async () => await snooze.result.current.mutate(7))

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(mockedRefetchScoped).toHaveBeenCalledTimes(2)
    expect(snooze.result.current.isError).toBe(false)
    expect(snooze.result.current.hasRefreshError).toBe(false)
  })

  it('exposes exhausted refresh recovery and retries without repeating the snooze', async () => {
    const refreshFailure = new Error('refresh unavailable')
    mockedRefetchScoped.mockRejectedValue(refreshFailure)
    const snooze = renderSnooze()

    await act(async () => await snooze.result.current.mutate(7))

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(mockedRefetchScoped).toHaveBeenCalledTimes(2)
    expect(snooze.result.current.isError).toBe(false)
    expect(snooze.result.current.hasRefreshError).toBe(true)
    expect(snooze.result.current.refreshError).toBe(refreshFailure)

    mockedRefetchScoped.mockResolvedValue(undefined)
    await act(async () => {
      await expect(snooze.result.current.retryRefresh()).resolves.toBe(true)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(1)
    expect(mockedRefetchScoped).toHaveBeenCalledTimes(3)
    expect(snooze.result.current.hasRefreshError).toBe(false)
    expect(snooze.result.current.isPending).toBe(false)
  })

  it('blocks duplicate snooze submission while an explicit refresh retry is pending', async () => {
    const refreshFailure = new Error('refresh unavailable')
    mockedRefetchScoped.mockRejectedValue(refreshFailure)
    const snooze = renderSnooze()
    await act(async () => await snooze.result.current.mutate(7))

    let resolveRefresh: (() => void) | undefined
    // SAFETY: test controls resolution; returning a pending Promise matches the mocked refetch return shape.
    mockedRefetchScoped.mockReturnValue(new Promise((resolve) => { resolveRefresh = resolve }) as never)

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
    const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
    vi.mocked(protectedRollMutationApi.snooze)
      .mockRejectedValueOnce(timeout)
      .mockResolvedValueOnce(committedSnooze)
    mockedIsAmbiguous.mockReturnValue(true)

    const snooze = renderSnooze()
    let outcome: Awaited<ReturnType<typeof snooze.result.current.mutate>> | undefined
    await act(async () => { outcome = await snooze.result.current.mutate(7) })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(2)
    expect(outcome?.response).toEqual(committedSnooze)
    expect(outcome?.refreshed).toBe(true)
    expect(mockedRefetchScoped).toHaveBeenCalled()
    expect(mockedInvalidate).toHaveBeenCalled()
    expect(snooze.result.current.isError).toBe(false)
  })

  it('reconciles a committed snooze when the replay is also lost (#6029)', async () => {
    const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
    vi.mocked(protectedRollMutationApi.snooze).mockRejectedValue(timeout)
    mockedIsAmbiguous.mockReturnValue(true)
    mockedReconcileOffer.mockResolvedValue({ committed: true })

    const snooze = renderSnooze()
    let outcome: Awaited<ReturnType<typeof snooze.result.current.mutate>> | undefined
    await act(async () => { outcome = await snooze.result.current.mutate(7) })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(2)
    expect(mockedReconcileOffer).toHaveBeenCalledWith(7, client, expect.objectContaining({ onCommitted: expect.any(Function) }))
    expect(outcome).toEqual({ response: undefined, refreshed: true, refreshError: null })
    expect(snooze.result.current.isError).toBe(false)
  })

  it('surfaces the original failure when ambiguous replay and reconciliation fail', async () => {
    const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
    const reconcileErr = new Error('reconcile failed')
    vi.mocked(protectedRollMutationApi.snooze).mockRejectedValue(timeout)
    mockedIsAmbiguous.mockReturnValue(true)
    mockedReconcileOffer.mockRejectedValue(reconcileErr)

    const snooze = renderSnooze()
    await act(async () => {
      await expect(snooze.result.current.mutate(7)).rejects.toBe(timeout)
    })

    expect(protectedRollMutationApi.snooze).toHaveBeenCalledTimes(2)
    expect(mockedReconcileOffer).toHaveBeenCalled()
    expect(snooze.result.current.isError).toBe(true)
  })
})
