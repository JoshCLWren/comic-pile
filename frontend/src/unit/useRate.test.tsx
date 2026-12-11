import { type ReactNode } from 'react'
import { act, renderHook } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, expect, it, vi } from 'vitest'
import { useRate } from '../hooks/useRate'
import { applyCommittedRollDie, applyRatedThreadCache } from '../query/cacheEffects'
import { queryClient } from '../query/queryClient'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import {
  isAmbiguousNetworkFailure,
  isAuthenticationMutationFailure,
  reconcileAmbiguousRollMutation,
  recoverProtectedRollMutation,
  refetchRollScopedResources,
} from '../hooks/rollMutationReconciliation'
import type { RatePayload, RateResponsePayload, Thread } from '../types'
import { cast } from '../utils/cast'

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

vi.mock('../services/protectedRollMutationApi', () => ({ protectedRollMutationApi: { rate: vi.fn(), snooze: vi.fn(), bootstrap: vi.fn() } }))
vi.mock('../query/cacheEffects', () => ({
  applyCommittedRollDie: vi.fn(),
  applyRatedThreadCache: vi.fn(),
}))
vi.mock('../hooks/rollMutationReconciliation', () => ({
  isAmbiguousNetworkFailure: vi.fn(() => false),
  isAuthenticationMutationFailure: vi.fn(() => false),
  reconcileAmbiguousRollMutation: vi.fn(),
  recoverProtectedRollMutation: vi.fn(),
  refetchRollScopedResources: vi.fn(),
}))

const mockedProtectedApi = vi.mocked(protectedRollMutationApi)
const mockedApplyRatedThreadCache = vi.mocked(applyRatedThreadCache)
const mockedApplyCommittedRollDie = vi.mocked(applyCommittedRollDie)
const mockedIsAmbiguous = vi.mocked(isAmbiguousNetworkFailure)
const mockedIsAuth = vi.mocked(isAuthenticationMutationFailure)
const mockedReconcile = vi.mocked(reconcileAmbiguousRollMutation)
const mockedRecover = vi.mocked(recoverProtectedRollMutation)
const mockedRefetchScoped = vi.mocked(refetchRollScopedResources)

const thread: RateResponsePayload = { id: 1, title: 'Saga', issues_remaining: 3, total_issues: 10, queue_position: 2, status: 'active', is_blocked: false, blocking_reasons: [], last_activity_at: null, last_rating: null, notes: null, is_test: false, created_at: '2026-08-03T00:00:00Z', die_after: 12 }

beforeEach(() => {
  vi.clearAllMocks()
  mockedProtectedApi.rate.mockResolvedValue(thread)
  mockedApplyRatedThreadCache.mockResolvedValue()
  mockedRefetchScoped.mockResolvedValue()
  mockedIsAmbiguous.mockReturnValue(false)
  mockedIsAuth.mockReturnValue(false)
  globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT'
})

it('submits ratings, applies the authoritative thread cache, and refetches scoped resources', async () => {
  const { result } = renderHook(() => useRate(), { wrapper })
  const payload: RatePayload = { thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }
  let response: Awaited<ReturnType<typeof result.current.mutate>> | undefined
  await act(async () => { response = await result.current.mutate(payload) })
  expect(mockedProtectedApi.rate).toHaveBeenCalledWith(payload)
  expect(mockedApplyCommittedRollDie).toHaveBeenCalledWith(queryClient, 12)
  expect(mockedApplyRatedThreadCache).toHaveBeenCalledWith(queryClient, thread, { refetchRollBootstrap: false })
  expect(mockedRefetchScoped).toHaveBeenCalledWith(queryClient)
  expect(response).toEqual({ rate: thread, refreshed: true })
  expect(result.current.isError).toBe(false)
})

it('shares one in-flight request across repeated submissions', async () => {
  let resolveRequest: (() => void) | undefined
  // SAFETY: Test controls promise resolution; resolving with undefined satisfies the mocked rate promise that the hook awaits.
  mockedProtectedApi.rate.mockReturnValue(
    new Promise((resolve) => {
      resolveRequest = () => resolve(cast<Thread>(undefined))
    }),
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
  expect(mockedRefetchScoped).toHaveBeenCalledTimes(1)
  expect(result.current.isPending).toBe(false)
  expect(result.current.isError).toBe(false)
})

it('reconciles a committed rating after an ambiguous network failure', async () => {
  const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
  mockedProtectedApi.rate.mockRejectedValue(timeout)
  mockedIsAmbiguous.mockReturnValue(true)
  mockedReconcile.mockResolvedValue({ committed: true })
  const { result } = renderHook(() => useRate(), { wrapper })
  const payload: RatePayload = { thread_id: 1, rating: 3, issue_id: 1, source: 'roll_offer' }
  let response: Awaited<ReturnType<typeof result.current.mutate>> | undefined
  await act(async () => { response = await result.current.mutate(payload) })
  expect(mockedApplyRatedThreadCache).not.toHaveBeenCalled()
  expect(mockedReconcile).toHaveBeenCalledWith(queryClient)
  expect(globalThis.document.cookie).toContain('%5B1%5D')
  expect(response).toEqual({ rate: undefined, refreshed: true })
  expect(result.current.isError).toBe(false)
})

it('surfaces an ambiguous timeout when reconciliation shows the rating did not commit', async () => {
  const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
  mockedProtectedApi.rate.mockRejectedValue(timeout)
  mockedIsAmbiguous.mockReturnValue(true)
  mockedReconcile.mockResolvedValue({ committed: false })
  const { result } = renderHook(() => useRate(), { wrapper })
  const payload: RatePayload = { thread_id: 1, rating: 3, issue_id: 1, source: 'roll_offer' }
  let request!: Promise<unknown>
  act(() => { request = result.current.mutate(payload) })
  await act(async () => { await expect(request).rejects.toBe(timeout) })
  expect(mockedApplyRatedThreadCache).not.toHaveBeenCalled()
  expect(result.current.isError).toBe(true)
})

it('keeps a successful rating successful when scoped-resource refresh fails', async () => {
  mockedRefetchScoped.mockRejectedValueOnce(new Error('refresh unavailable'))
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => {
    await expect(result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' })).resolves.toEqual({ rate: thread, refreshed: false })
  })
  expect(mockedApplyCommittedRollDie).toHaveBeenCalledWith(queryClient, 12)
  expect(result.current.isError).toBe(false)
})

it('marks ordinary rating failures as errors and rethrows them', async () => {
  const failure = new Error('rating unavailable'); mockedProtectedApi.rate.mockRejectedValue(failure)
  const { result } = renderHook(() => useRate(), { wrapper }); let request!: Promise<unknown>
  act(() => { request = result.current.mutate({ thread_id: 1, rating: 2, issue_id: 1, source: 'roll_offer' }) })
  await act(async () => { await expect(request).rejects.toBe(failure) })
  expect(result.current.isError).toBe(true); expect(result.current.isPending).toBe(false)
})

it('temporarily snoozes a below-threshold Roll rating so it leaves the next pool (#4699)', async () => {
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => { await result.current.mutate({ thread_id: 1, rating: 0.5, issue_id: 1, source: 'roll_offer' }) })
  expect(globalThis.document.cookie).toContain('%5B1%5D')
})

it('does not snooze at or above the rating threshold', async () => {
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => { await result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }) })
  expect(globalThis.document.cookie).not.toContain('comicpile_roll_snoozes=%5B')
})

it('does not snooze a manual direct rating even when below threshold', async () => {
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => { await result.current.mutate({ thread_id: 1, rating: 0.5, issue_id: 1, source: 'direct' }) })
  expect(globalThis.document.cookie).not.toContain('comicpile_roll_snoozes=%5B')
})

it('does not snooze a finished series, which already leaves the pool', async () => {
  mockedProtectedApi.rate.mockResolvedValue({ ...thread, issues_remaining: 0, status: 'completed' })
  const { result } = renderHook(() => useRate(), { wrapper })
  await act(async () => { await result.current.mutate({ thread_id: 1, rating: 0.5, issue_id: 1, source: 'roll_offer' }) })
  expect(globalThis.document.cookie).not.toContain('comicpile_roll_snoozes=%5B')
})
