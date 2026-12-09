import { type ReactNode } from 'react'
import { act, renderHook } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, expect, it, vi } from 'vitest'
import { useRate } from '../hooks/useRate'
import { applyCommittedRollDie, applyRatedThreadCache } from '../query/cacheEffects'
import { queryClient } from '../query/queryClient'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import type { RatePayload, RateResponsePayload, Thread } from '../types'
import type { RollScopedSnapshot } from '../services/apiTypes'
import { clearAllRollPendingSelections, readRollPendingSelection, seedRollPendingSelectionFromOffer } from '../state/rollPendingSelection'
import { cast } from '../utils/cast'

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

vi.mock('../services/protectedRollMutationApi', () => ({ protectedRollMutationApi: { rate: vi.fn(), snooze: vi.fn(), scopedSnapshot: vi.fn() } }))
vi.mock('../query/cacheEffects', () => ({
  applyCommittedRollDie: vi.fn(),
  applyRatedThreadCache: vi.fn(),
}))

const mockedProtectedApi = vi.mocked(protectedRollMutationApi)
const mockedApplyRatedThreadCache = vi.mocked(applyRatedThreadCache)
const mockedApplyCommittedRollDie = vi.mocked(applyCommittedRollDie)
const thread: RateResponsePayload = { id: 1, title: 'Saga', issues_remaining: 3, total_issues: 10, queue_position: 2, status: 'active', is_blocked: false, blocking_reasons: [], last_activity_at: null, last_rating: null, notes: null, is_test: false, created_at: '2026-08-03T00:00:00Z', die_after: 12 }
function scopedSnapshot(cardStatus: 'read' | 'unread'): RollScopedSnapshot {
  return {
    dieState: { die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: { thread_id: 1, issue_id: 1, issue_number: '1', result: 1, die: 6, rolled_at: '2026-01-01T00:00:00.000Z' } },
    eligible: { die: 6, issue_ids: [], thread_ids: [], pool_reason: 'ready' },
    // SAFETY: only the fields the reconciliation proof reads are exercised here.
    cards: [{ issue_id: 1, status: cardStatus, rating: cardStatus === 'read' ? 3 : null } as RollScopedSnapshot['cards'][number]],
  }
}

beforeEach(() => { vi.clearAllMocks(); clearAllRollPendingSelections(); mockedProtectedApi.rate.mockResolvedValue(thread); mockedApplyRatedThreadCache.mockResolvedValue(); globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT' })

it('submits ratings, applies the authoritative thread cache, and refreshes scoped Roll state', async () => {
  const { result } = renderHook(() => useRate(), { wrapper }); const payload: RatePayload = { thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }; let response: Awaited<ReturnType<typeof result.current.mutate>> | undefined; await act(async () => { response = await result.current.mutate(payload) }); expect(mockedProtectedApi.rate).toHaveBeenCalledWith(payload); expect(mockedApplyRatedThreadCache).toHaveBeenCalledWith(queryClient, thread, { refetchRollResources: false }); expect(response?.rate).toBe(thread); expect(response?.refreshed).toBe(true); expect(result.current.isError).toBe(false)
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
  expect(result.current.isPending).toBe(false)
  expect(result.current.isError).toBe(false)
})

it('reconciles a committed rating after the delayed response crosses the client timeout', async () => {
  vi.useFakeTimers(); const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' }); mockedProtectedApi.rate.mockImplementation(() => new Promise((_, reject) => { setTimeout(() => reject(timeout), 10_000) })); mockedProtectedApi.scopedSnapshot.mockResolvedValue(scopedSnapshot('read'));
  // SAFETY: fake timers only; the hook's delayed reconciliation is awaited below.
  try { const { result } = renderHook(() => useRate(), { wrapper }); const payload: RatePayload = { thread_id: 1, rating: 3, issue_id: 1, source: 'roll_offer' }; let firstRequest: Promise<unknown> | undefined; let secondRequest: Promise<unknown> | undefined; act(() => { firstRequest = result.current.mutate(payload); secondRequest = result.current.mutate(payload) }); expect(mockedProtectedApi.rate).toHaveBeenCalledTimes(1); expect(result.current.isPending).toBe(true); await act(async () => { await vi.advanceTimersByTimeAsync(10_000); await Promise.all([firstRequest, secondRequest]) }); expect(mockedApplyRatedThreadCache).not.toHaveBeenCalled(); expect(mockedProtectedApi.scopedSnapshot).toHaveBeenCalledTimes(1); expect(globalThis.document.cookie).toContain('%5B1%5D'); expect(result.current.isError).toBe(false); expect(result.current.isPending).toBe(false) } finally { vi.useRealTimers() }
})

it('surfaces a delayed timeout when authoritative state still has the same pending thread', async () => {
  vi.useFakeTimers(); const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' }); mockedProtectedApi.rate.mockImplementation(() => new Promise((_, reject) => { setTimeout(() => reject(timeout), 10_000) })); mockedProtectedApi.scopedSnapshot.mockResolvedValue(scopedSnapshot('unread'));
  try { const { result } = renderHook(() => useRate(), { wrapper }); const payload: RatePayload = { thread_id: 1, rating: 3, issue_id: 1, source: 'roll_offer' }; let request!: Promise<unknown>; act(() => { request = result.current.mutate(payload) }); const rejection = expect(request).rejects.toBe(timeout); await act(async () => { await vi.advanceTimersByTimeAsync(10_000); await rejection }); expect(mockedApplyRatedThreadCache).not.toHaveBeenCalled(); expect(mockedProtectedApi.scopedSnapshot).toHaveBeenCalledTimes(1); expect(result.current.isError).toBe(true); expect(result.current.isPending).toBe(false) } finally { vi.useRealTimers() }
})

it('keeps a successful rating successful when the follow-up scoped refresh fails', async () => {
  const failingClient = new QueryClient()
  vi.spyOn(failingClient, 'invalidateQueries').mockRejectedValue(new Error('refresh unavailable'))
  const { result } = renderHook(() => useRate({ queryClientInstance: failingClient }), { wrapper })
  await act(async () => { await expect(result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' })).resolves.toEqual({ rate: thread, refreshed: false }) })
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

it('clears the browser-owned pending selection on a successful rating of that exact issue', async () => {
  seedRollPendingSelectionFromOffer(null, { thread_id: 1, issue_id: 1 })
  const { result } = renderHook(() => useRate(), { wrapper })

  await act(async () => {
    await result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' })
  })

  expect(readRollPendingSelection(null)).toBeNull()
})

it('keeps the browser-owned pending selection when the rating request fails', async () => {
  seedRollPendingSelectionFromOffer(null, { thread_id: 1, issue_id: 1 })
  mockedProtectedApi.rate.mockRejectedValue(new Error('rating unavailable'))
  const { result } = renderHook(() => useRate(), { wrapper })

  await act(async () => {
    await expect(result.current.mutate({ thread_id: 1, rating: 4, issue_id: 1, source: 'roll_offer' }))
      .rejects.toThrow('rating unavailable')
  })

  expect(readRollPendingSelection(null)?.issueId).toBe(1)
})

it('keeps the browser-owned pending selection when a different issue is rated successfully', async () => {
  seedRollPendingSelectionFromOffer(null, { thread_id: 1, issue_id: 1 })
  const { result } = renderHook(() => useRate(), { wrapper })

  await act(async () => {
    await result.current.mutate({ thread_id: 2, rating: 4, issue_id: 2, source: 'direct' })
  })

  expect(readRollPendingSelection(null)?.issueId).toBe(1)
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
