import { type ReactNode } from 'react'
import { act, renderHook } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, expect, it, vi } from 'vitest'
import { useRate } from '../hooks/useRate'
import { applyCommittedRollDie, applyRatedThreadCache, refetchRollScopedResources } from '../query/cacheEffects'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import { rollBootstrapApi } from '../services/rollBootstrapApi'
import type { RatePayload, RateResponsePayload, Thread } from '../types'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import { cast } from '../utils/cast'

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

vi.mock('../services/protectedRollMutationApi', () => ({
  protectedRollMutationApi: { rate: vi.fn(), snooze: vi.fn() },
}))
vi.mock('../services/rollBootstrapApi', () => ({ rollBootstrapApi: { get: vi.fn() } }))
vi.mock('../query/cacheEffects', () => ({
  applyCommittedRollDie: vi.fn(),
  applyRatedThreadCache: vi.fn(),
  refetchRollScopedResources: vi.fn().mockResolvedValue(undefined),
}))

const mockedProtectedApi = vi.mocked(protectedRollMutationApi)
const mockedRollBootstrapApi = vi.mocked(rollBootstrapApi)
const mockedApplyRatedThreadCache = vi.mocked(applyRatedThreadCache)
const mockedApplyCommittedRollDie = vi.mocked(applyCommittedRollDie)
const mockedRefetchScoped = vi.mocked(refetchRollScopedResources)
const thread: RateResponsePayload = { id: 1, title: 'Saga', issues_remaining: 3, total_issues: 10, queue_position: 2, status: 'active', is_blocked: false, blocking_reasons: [], last_activity_at: null, last_rating: null, notes: null, is_test: false, created_at: '2026-08-03T00:00:00Z', die_after: 12 }
const bootstrapState = (pendingThreadId: number | null): RollBootstrapResponse => ({
  user_id: 1,
  pending_thread_id: pendingThreadId,
  last_rolled_result: pendingThreadId === null ? null : 1,
  active_thread: null,
  roll_pool: [],
  snoozed_threads: [],
  snoozed_count: 0,
})

beforeEach(() => {
  vi.clearAllMocks()
  mockedRefetchScoped.mockResolvedValue(undefined)
  mockedProtectedApi.rate.mockResolvedValue(thread)
  mockedRollBootstrapApi.get.mockResolvedValue(bootstrapState(null))
  mockedApplyRatedThreadCache.mockResolvedValue()
  globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT'
})

it('submits ratings, applies the thread cache, and refreshes scoped resources without a bootstrap GET', async () => {
  const { result } = renderHook(() => useRate(), { wrapper })
  const payload: RatePayload = { thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }
  let response: Awaited<ReturnType<typeof result.current.mutate>> | undefined
  await act(async () => { response = await result.current.mutate(payload) })
  expect(mockedProtectedApi.rate).toHaveBeenCalledWith(payload)
  expect(mockedApplyRatedThreadCache).toHaveBeenCalledWith(queryClient, thread, { refetchRollBootstrap: false })
  expect(mockedRefetchScoped).toHaveBeenCalledWith(queryClient)
  expect(response).toEqual({ rate: thread, refreshed: true })
  expect(mockedRollBootstrapApi.get).not.toHaveBeenCalled()
  expect(result.current.isError).toBe(false)
})

it('shares one in-flight request across repeated submissions', async () => {
  let resolveRequest: (() => void) | undefined
  // SAFETY: Test controls promise resolution; resolving with undefined satisfies the mocked rate promise that the hook awaits.
  mockedProtectedApi.rate.mockReturnValue(
    new Promise((resolve) => { resolveRequest = () => resolve(cast<Thread>(undefined)) }),
  )
  const { result } = renderHook(() => useRate(), { wrapper })
  const payload: RatePayload = { thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }
  let firstRequest: Promise<unknown> | undefined
  let secondRequest: Promise<unknown> | undefined
  act(() => {
    firstRequest = result.current.mutate(payload)
    secondRequest = result.current.mutate(payload)
  })
  expect(mockedProtectedApi.rate).toHaveBeenCalledTimes(1)
  expect(result.current.isPending).toBe(true)
  await act(async () => {
    resolveRequest?.()
    await Promise.all([firstRequest, secondRequest])
  })
  expect(mockedApplyRatedThreadCache).toHaveBeenCalledTimes(1)
  expect(mockedRefetchScoped).toHaveBeenCalledWith(queryClient)
  expect(result.current.isPending).toBe(false)
  expect(result.current.isError).toBe(false)
})

function rateAfterTimeout(payload: RatePayload) {
  const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
  mockedProtectedApi.rate.mockRejectedValue(timeout)
  const { result } = renderHook(() => useRate(), { wrapper })
  return { result, timeout, request: () => result.current.mutate(payload) }
}

it('keeps an ambiguous timeout unresolved when the rated issue is still eligible', async () => {
  const eligibleKey = queryKeys.roll.eligibleIssueIds()
  queryClient.setQueryData(eligibleKey, { die: 6, issue_ids: [1, 2], thread_ids: [1, 2] })
  mockedRefetchScoped.mockImplementation(async (client) => {
    client.setQueryData(eligibleKey, { die: 6, issue_ids: [1, 2], thread_ids: [1, 2] })
  })
  try {
    const payload: RatePayload = { thread_id: 1, rating: 3, issue_id: 1, source: 'roll_offer' }
    const { result, timeout, request } = rateAfterTimeout(payload)
    await act(async () => {
      await expect(request()).rejects.toBe(timeout)
    })
    expect(mockedRefetchScoped).toHaveBeenCalled()
    expect(globalThis.document.cookie).not.toContain('%5B1%5D')
    expect(result.current.isError).toBe(true)
  } finally {
    queryClient.removeQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
  }
})

it('reports an ambiguous timeout as committed once the rated issue leaves the eligible pool', async () => {
  const eligibleKey = queryKeys.roll.eligibleIssueIds()
  queryClient.setQueryData(eligibleKey, { die: 6, issue_ids: [1, 2], thread_ids: [1, 2] })
  mockedRefetchScoped.mockImplementation(async (client) => {
    client.setQueryData(eligibleKey, { die: 6, issue_ids: [2], thread_ids: [2] })
  })
  try {
    const payload: RatePayload = { thread_id: 1, rating: 3, issue_id: 1, source: 'roll_offer' }
    const { result, request } = rateAfterTimeout(payload)
    await act(async () => {
      await expect(request()).resolves.toEqual({ rate: undefined, refreshed: true })
    })
    expect(mockedApplyRatedThreadCache).not.toHaveBeenCalled()
    expect(globalThis.document.cookie).toContain('%5B1%5D')
    expect(result.current.isError).toBe(false)
  } finally {
    queryClient.removeQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
  }
})

it('reports refreshed:false when the refresh after authentication recovery fails', async () => {
  mockedProtectedApi.rate
    .mockRejectedValueOnce({ response: { status: 401 } })
    .mockResolvedValueOnce(thread)
  mockedRefetchScoped
    .mockResolvedValueOnce(undefined)
    .mockRejectedValueOnce(new Error('refresh unavailable'))
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => {
    await expect(result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }))
      .resolves.toEqual({ rate: thread, refreshed: false })
  })
  expect(mockedProtectedApi.rate).toHaveBeenCalledTimes(2)
  expect(result.current.isError).toBe(false)
})

it('keeps a successful rating successful when the scoped refresh fails', async () => {
  mockedRefetchScoped.mockRejectedValue(new Error('refresh unavailable'))
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => {
    await expect(result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }))
      .resolves.toEqual({ rate: thread, refreshed: false })
  })
  expect(mockedApplyCommittedRollDie).toHaveBeenCalledWith(queryClient, 12)
  expect(result.current.isError).toBe(false)
})

it('marks ordinary rating failures as errors and rethrows them', async () => {
  const failure = new Error('rating unavailable')
  mockedProtectedApi.rate.mockRejectedValue(failure)
  const { result } = renderHook(() => useRate(), { wrapper })
  let request!: Promise<unknown>
  act(() => { request = result.current.mutate({ thread_id: 1, rating: 2, issue_id: 1, source: 'roll_offer' }) })
  await act(async () => { await expect(request).rejects.toBe(failure) })
  expect(result.current.isError).toBe(true)
  expect(result.current.isPending).toBe(false)
})

it('temporarily snoozes a below-threshold Roll rating so it leaves the next pool (#4699)', async () => {
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => {
    await result.current.mutate({ thread_id: 1, rating: 0.5, issue_id: 1, source: 'roll_offer' })
  })
  expect(globalThis.document.cookie).toContain('%5B1%5D')
  expect(mockedRefetchScoped).toHaveBeenCalledWith(queryClient)
})

it('does not snooze at or above the rating threshold', async () => {
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => {
    await result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' })
  })
  expect(globalThis.document.cookie).not.toContain('comicpile_roll_snoozes=%5B')
})

it('does not snooze a manual direct rating even when below threshold', async () => {
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => {
    await result.current.mutate({ thread_id: 1, rating: 0.5, issue_id: 1, source: 'direct' })
  })
  expect(globalThis.document.cookie).not.toContain('comicpile_roll_snoozes=%5B')
})

it('does not snooze a finished series, which already leaves the pool', async () => {
  mockedProtectedApi.rate.mockResolvedValue({ ...thread, issues_remaining: 0, status: 'completed' })
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => {
    await result.current.mutate({ thread_id: 1, rating: 0.5, issue_id: 1, source: 'roll_offer' })
  })
  expect(globalThis.document.cookie).not.toContain('comicpile_roll_snoozes=%5B')
})
