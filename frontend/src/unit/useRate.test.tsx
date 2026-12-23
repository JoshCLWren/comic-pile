import { type ReactNode } from 'react'
import { act, renderHook } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { MockInstance } from 'vitest'
import { useRate } from '../hooks/useRate'
import { applyRatedThreadCache } from '../query/cacheEffects'
import { applyCommittedRollDie, invalidateRollResourcesAfterSnooze } from '../query/rollCacheEffects'
import { queryKeys } from '../query/queryKeys'
import type { CacheEffectsApi, ProtectedRollMutationApi } from '../services/apiTypes'
import type { RatePayload, RateResponsePayload } from '../types'

function wrapper({ children }: { children: ReactNode }) {
  const reactClient = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={reactClient}>{children}</QueryClientProvider>
}

/**
 * useRate takes its protected Roll client, cache effects and query client as
 * dependencies. Each test injects a rate spy, the real cache effects wrapped in
 * spies, and its own query client. The scoped Roll refresh is the real one: it
 * invalidates the die, eligible pool and cards on that client, so a spy on the
 * client's invalidateQueries observes it and can stand in for its outcome.
 */
const rate = vi.fn<ProtectedRollMutationApi['rate']>()
const protectedApi: ProtectedRollMutationApi = { rate, snooze: vi.fn() }
const cacheEffects = {
  applyRatedThreadCache: vi.fn(applyRatedThreadCache),
  applyCommittedRollDie: vi.fn(applyCommittedRollDie),
  invalidateRollResourcesAfterSnooze,
} satisfies CacheEffectsApi
const mockedApplyRatedThreadCache = cacheEffects.applyRatedThreadCache
const mockedApplyCommittedRollDie = cacheEffects.applyCommittedRollDie

let client: QueryClient
let invalidateSpy: MockInstance<QueryClient['invalidateQueries']>
let refreshRound: number
let failingRefreshRounds: Set<number>
let onRefresh: (() => void) | null

function renderRate() {
  return renderHook(() => useRate({ protectedApi, cacheEffects, queryClientInstance: client }), { wrapper })
}

/** How many scoped Roll refreshes (die, eligible pool and cards) ran. */
function scopedRefreshes(): number {
  return refreshRound
}

const thread: RateResponsePayload = { id: 1, title: 'Saga', issues_remaining: 3, total_issues: 10, queue_position: 2, status: 'active', is_blocked: false, blocking_reasons: [], last_activity_at: null, last_rating: null, notes: null, is_test: false, created_at: '2026-08-03T00:00:00Z', die_after: 12 }
beforeEach(() => {
  vi.clearAllMocks()
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  refreshRound = 0
  failingRefreshRounds = new Set()
  onRefresh = null
  const realInvalidate = client.invalidateQueries.bind(client)
  invalidateSpy = vi.spyOn(client, 'invalidateQueries').mockImplementation(async (filters, options) => {
    // The scoped refresh starts by invalidating the exact die-state read and
    // asks for its failure to propagate; other cache effects do not.
    if (
      JSON.stringify(filters?.queryKey) === JSON.stringify(queryKeys.roll.dieState())
      && options?.throwOnError === true
    ) {
      refreshRound += 1
      onRefresh?.()
      if (failingRefreshRounds.has(refreshRound)) throw new Error('refresh unavailable')
    }
    return realInvalidate(filters, options)
  })
  rate.mockResolvedValue(thread)
  globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT'
})

afterEach(() => {
  invalidateSpy.mockRestore()
  client.clear()
})

it('submits ratings, applies the thread cache, and refreshes scoped resources', async () => {
  const { result } = renderRate()
  const payload: RatePayload = { thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }
  let response: Awaited<ReturnType<typeof result.current.mutate>> | undefined
  await act(async () => { response = await result.current.mutate(payload) })
  expect(rate).toHaveBeenCalledWith(payload)
  expect(mockedApplyRatedThreadCache).toHaveBeenCalledWith(client, thread)
  expect(scopedRefreshes()).toBe(1)
  expect(response).toEqual({ rate: thread, refreshed: true })
  expect(result.current.isError).toBe(false)
})

it('shares one in-flight request across repeated submissions', async () => {
  let resolveRequest: (() => void) | undefined
  rate.mockReturnValue(
    new Promise((resolve) => { resolveRequest = () => resolve(thread) }),
  )
  const { result } = renderRate()
  const payload: RatePayload = { thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }
  let firstRequest: Promise<unknown> | undefined
  let secondRequest: Promise<unknown> | undefined
  act(() => {
    firstRequest = result.current.mutate(payload)
    secondRequest = result.current.mutate(payload)
  })
  expect(rate).toHaveBeenCalledTimes(1)
  expect(result.current.isPending).toBe(true)
  await act(async () => {
    resolveRequest?.()
    await Promise.all([firstRequest, secondRequest])
  })
  expect(mockedApplyRatedThreadCache).toHaveBeenCalledTimes(1)
  expect(scopedRefreshes()).toBe(1)
  expect(result.current.isPending).toBe(false)
  expect(result.current.isError).toBe(false)
})

function rateAfterTimeout(payload: RatePayload) {
  const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
  rate.mockRejectedValue(timeout)
  const { result } = renderRate()
  return { result, timeout, request: () => result.current.mutate(payload) }
}

it('keeps an ambiguous timeout unresolved when the rated issue is still eligible', async () => {
  const eligibleKey = queryKeys.roll.eligibleIssueIdsAll()
  client.setQueryData(eligibleKey, { die: 6, issue_ids: [1, 2], thread_ids: [1, 2] })
  onRefresh = () => {
    client.setQueryData(eligibleKey, { die: 6, issue_ids: [1, 2], thread_ids: [1, 2] })
  }
  {
    const payload: RatePayload = { thread_id: 1, rating: 3, issue_id: 1, source: 'roll_offer' }
    const { result, timeout, request } = rateAfterTimeout(payload)
    await act(async () => {
      await expect(request()).rejects.toBe(timeout)
    })
    expect(scopedRefreshes()).toBe(1)
    expect(globalThis.document.cookie).not.toContain('%5B1%5D')
    expect(result.current.isError).toBe(true)
  }
})

it('reports an ambiguous timeout as committed once the rated issue leaves the eligible pool', async () => {
  const eligibleKey = queryKeys.roll.eligibleIssueIdsAll()
  client.setQueryData(eligibleKey, { die: 6, issue_ids: [1, 2], thread_ids: [1, 2] })
  onRefresh = () => {
    client.setQueryData(eligibleKey, { die: 6, issue_ids: [2], thread_ids: [2] })
  }
  {
    const payload: RatePayload = { thread_id: 1, rating: 3, issue_id: 1, source: 'roll_offer' }
    const { result, request } = rateAfterTimeout(payload)
    await act(async () => {
      await expect(request()).resolves.toEqual({ rate: undefined, refreshed: true })
    })
    expect(mockedApplyRatedThreadCache).not.toHaveBeenCalled()
    expect(globalThis.document.cookie).toContain('%5B1%5D')
    expect(result.current.isError).toBe(false)
  }
})

it('reports refreshed:false when the refresh after authentication recovery fails', async () => {
  rate
    .mockRejectedValueOnce({ response: { status: 401 } })
    .mockResolvedValueOnce(thread)
  // The recovery refresh succeeds; the refresh after the retried write fails.
  failingRefreshRounds = new Set([2])
  const { result } = renderRate()
  await act(async () => {
    await expect(result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }))
      .resolves.toEqual({ rate: thread, refreshed: false })
  })
  expect(rate).toHaveBeenCalledTimes(2)
  expect(result.current.isError).toBe(false)
})

it('keeps a successful rating successful when the scoped refresh fails', async () => {
  failingRefreshRounds = new Set([1])
  const { result } = renderRate()
  await act(async () => {
    await expect(result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }))
      .resolves.toEqual({ rate: thread, refreshed: false })
  })
  expect(mockedApplyCommittedRollDie).toHaveBeenCalledWith(client, 12)
  expect(client.getQueryData<{ die: number }>(queryKeys.roll.dieState())?.die).toBe(12)
  expect(result.current.isError).toBe(false)
})

it('marks ordinary rating failures as errors and rethrows them', async () => {
  const failure = new Error('rating unavailable')
  rate.mockRejectedValue(failure)
  const { result } = renderRate()
  let request!: Promise<unknown>
  act(() => { request = result.current.mutate({ thread_id: 1, rating: 2, issue_id: 1, source: 'roll_offer' }) })
  await act(async () => { await expect(request).rejects.toBe(failure) })
  expect(result.current.isError).toBe(true)
  expect(result.current.isPending).toBe(false)
})

it('temporarily snoozes a below-threshold Roll rating so it leaves the next pool (#4699)', async () => {
  const { result } = renderRate()
  await act(async () => {
    await result.current.mutate({ thread_id: 1, rating: 0.5, issue_id: 1, source: 'roll_offer' })
  })
  expect(globalThis.document.cookie).toContain('%5B1%5D')
  expect(scopedRefreshes()).toBe(1)
})

it('does not snooze at or above the rating threshold', async () => {
  const { result } = renderRate()
  await act(async () => {
    await result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' })
  })
  expect(globalThis.document.cookie).not.toContain('comicpile_roll_snoozes=%5B')
})

it('does not snooze a manual direct rating even when below threshold', async () => {
  const { result } = renderRate()
  await act(async () => {
    await result.current.mutate({ thread_id: 1, rating: 0.5, issue_id: 1, source: 'direct' })
  })
  expect(globalThis.document.cookie).not.toContain('comicpile_roll_snoozes=%5B')
})

it('does not snooze a finished series, which already leaves the pool', async () => {
  rate.mockResolvedValue({ ...thread, issues_remaining: 0, status: 'completed' })
  const { result } = renderRate()
  await act(async () => {
    await result.current.mutate({ thread_id: 1, rating: 0.5, issue_id: 1, source: 'roll_offer' })
  })
  expect(globalThis.document.cookie).not.toContain('comicpile_roll_snoozes=%5B')
})
