import { type ReactNode } from 'react'
import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useRate } from '../hooks/useRate'
import type { RateMutationOutcome } from '../hooks/useRate'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { queryClient } from '../query/queryClient'
import { refetchRollScopedResources } from '../query/cacheEffects'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import { rollBootstrapApi } from '../services/rollBootstrapApi'
import { ToastProvider } from '../contexts/ToastProvider'
import type { RatePayload, Thread } from '../types'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import { useRollRating } from '../pages/RollPage/useRollRating'
import type { ThreadMetadata } from '../pages/RollPage/types'

vi.mock('../services/protectedRollMutationApi', () => ({
  protectedRollMutationApi: { rate: vi.fn(), snooze: vi.fn() },
}))
vi.mock('../services/rollBootstrapApi', () => ({
  rollBootstrapApi: { get: vi.fn(), switchPrerequisite: vi.fn() },
}))
vi.mock('../query/cacheEffects', () => ({
  applyRatedThreadCache: vi.fn().mockResolvedValue(undefined),
  applyCommittedRollDie: vi.fn(),
  refetchRollScopedResources: vi.fn().mockResolvedValue(undefined),
}))

const mockedProtectedApi = vi.mocked(protectedRollMutationApi)
const mockedBootstrapApi = vi.mocked(rollBootstrapApi)
const mockedRefetchScoped = vi.mocked(refetchRollScopedResources)

const THREAD: Thread = {
  id: 1,
  title: 'Saga',
  issues_remaining: 4,
  total_issues: 10,
  queue_position: 2,
  status: 'active',
  is_blocked: false,
  blocking_reasons: [],
  last_activity_at: null,
  last_rating: null,
  notes: null,
  is_test: false,
  created_at: '2026-08-03T00:00:00Z',
}

const METADATA: ThreadMetadata = {
  id: 1,
  thread_id: 1,
  title: 'Saga',
  issues_remaining: 5,
  queue_position: 1,
  total_issues: 10,
  issue_id: 11,
  issue_number: '5',
  next_issue_id: 12,
  next_issue_number: '6',
}

function bootstrapState(overrides: Partial<RollBootstrapResponse> = {}): RollBootstrapResponse {
  return {
    user_id: 1,
    pending_thread_id: 1,
    last_rolled_result: 4,
    active_thread: {
      id: 1,
      title: 'Saga',
      issues_remaining: 5,
      total_issues: 10,
      queue_position: 1,
      issue_number: '5',
      last_rolled_result: 4,
    },
    roll_pool: [{ id: 1, title: 'Saga' }],
    snoozed_threads: [],
    snoozed_count: 0,
    pool_reason: 'ready',
    ...overrides,
  }
}

const authoritativeState = () => bootstrapState({
  pending_thread_id: null,
  last_rolled_result: null,
  active_thread: null,
})

function wrap() {
  return function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={queryClient}>
        <ToastProvider>{children}</ToastProvider>
      </QueryClientProvider>
    )
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  queryClient.clear()
  mockedRefetchScoped.mockResolvedValue(undefined)
  mockedProtectedApi.rate.mockResolvedValue(THREAD)
  mockedBootstrapApi.get.mockResolvedValue(authoritativeState())
})

function useRateTransportHarness() {
  const bootstrap = useRollBootstrap()
  const rateMutation = useRate()
  const state = useRollPageState()
  const rating = useRollRating({ state, rateMutation, refetchBootstrap: bootstrap.refetch })
  return { bootstrap, rateMutation, state, rating }
}

async function enterRating(result: { current: ReturnType<typeof useRateTransportHarness> }) {
  await act(async () => { await result.current.rating.enterRatingView(THREAD.id, 4, METADATA) })
}

describe('Rate refreshes scoped Roll resources without a bootstrap GET (#6497)', () => {
  it('refreshes die-state, eligible ids and cards once after a rating and keeps the rating successful', async () => {
    mockedBootstrapApi.get.mockResolvedValueOnce(bootstrapState())

    const { result } = renderHook(() => useRateTransportHarness(), { wrapper: wrap() })
    await waitFor(() => expect(result.current.bootstrap.data).not.toBeNull())
    const initialFetches = mockedBootstrapApi.get.mock.calls.length

    await enterRating(result)
    await act(async () => { await result.current.rating.handleSubmitRating(false) })

    expect(mockedProtectedApi.rate).toHaveBeenCalledTimes(1)
    expect(mockedRefetchScoped).toHaveBeenCalledTimes(1)
    expect(mockedBootstrapApi.get.mock.calls.length - initialFetches).toBe(0)
    expect(result.current.state.errorMessage).toBe('')
  })

  it('issues no late bootstrap GET after the reconciliation window', async () => {
    mockedBootstrapApi.get.mockResolvedValueOnce(bootstrapState())

    const { result } = renderHook(() => useRateTransportHarness(), { wrapper: wrap() })
    await waitFor(() => expect(result.current.bootstrap.data).not.toBeNull())
    const initialFetches = mockedBootstrapApi.get.mock.calls.length

    await enterRating(result)
    await act(async () => { await result.current.rating.handleSubmitRating(false) })
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 25)) })

    expect(mockedProtectedApi.rate).toHaveBeenCalledTimes(1)
    expect(mockedBootstrapApi.get.mock.calls.length - initialFetches).toBe(0)
    expect(mockedRefetchScoped).toHaveBeenCalledTimes(1)
  })

  it('keeps the rating when the scoped refresh is unavailable', async () => {
    mockedBootstrapApi.get.mockResolvedValueOnce(bootstrapState())
    mockedRefetchScoped.mockRejectedValue(new Error('scoped refresh unavailable'))

    const { result } = renderHook(() => useRateTransportHarness(), { wrapper: wrap() })
    await waitFor(() => expect(result.current.bootstrap.data).not.toBeNull())

    await enterRating(result)
    await act(async () => {
      await result.current.rating.handleSubmitRating(false)
      await new Promise((resolve) => setTimeout(resolve, 25))
    })

    expect(mockedProtectedApi.rate).toHaveBeenCalledTimes(1)
    expect(result.current.state.errorMessage).toBe('')
  })

  it('rates a simple-migration thread with one post-rate scoped refresh and no bootstrap GET', async () => {
    mockedBootstrapApi.get.mockResolvedValueOnce(bootstrapState({ active_thread: null }))

    const { result } = renderHook(() => useRateTransportHarness(), { wrapper: wrap() })
    await waitFor(() => expect(result.current.bootstrap.data).not.toBeNull())
    const initialFetches = mockedBootstrapApi.get.mock.calls.length

    await act(async () => {
      await result.current.rating.enterRatingView(THREAD.id, 4, {
        ...METADATA,
        issues_remaining: 0,
        total_issues: null,
      })
    })
    await act(async () => { await result.current.rating.handleSubmitRating(false) })
    expect(result.current.state.showSimpleMigration).toBe(true)
    expect(mockedProtectedApi.rate).not.toHaveBeenCalled()

    await act(async () => {
      result.current.rating.handleSimpleMigrationComplete('5')
      await new Promise((resolve) => setTimeout(resolve, 25))
    })

    expect(mockedProtectedApi.rate).toHaveBeenCalledTimes(1)
    expect(mockedRefetchScoped).toHaveBeenCalledTimes(1)
    expect(mockedBootstrapApi.get.mock.calls.length - initialFetches).toBe(0)
    expect(result.current.state.errorMessage).toBe('')
  })
})

interface DirectRateMutation {
  mutate: (payload: RatePayload) => Promise<RateMutationOutcome>
  isPending: boolean
}

function useDirectRatingHarness(
  rateMutation: DirectRateMutation,
  refetchBootstrap: () => Promise<RollBootstrapResponse | undefined>,
) {
  const state = useRollPageState()
  const rating = useRollRating({ state, rateMutation, refetchBootstrap })
  return { state, rating }
}

describe('useRollRating consumes the rate outcome without a bootstrap refetch', () => {
  it('clears the rating view from the committed rate outcome', async () => {
    const mutate = vi.fn<(payload: RatePayload) => Promise<RateMutationOutcome>>()
      .mockResolvedValue({ rate: THREAD, refreshed: true })
    const rateMutation: DirectRateMutation = { mutate, isPending: false }
    const refetchBootstrap = vi.fn().mockResolvedValue(undefined)
    const { result } = renderHook(() => useDirectRatingHarness(rateMutation, refetchBootstrap), { wrapper: wrap() })

    await act(async () => { await result.current.rating.enterRatingView(THREAD.id, 4, METADATA) })
    await act(async () => { await result.current.rating.handleSubmitRating(false) })

    expect(mockedProtectedApi.rate).not.toHaveBeenCalled()
    expect(mutate).toHaveBeenCalledTimes(1)
    expect(refetchBootstrap).not.toHaveBeenCalled()
    expect(result.current.state.errorMessage).toBe('')
  })

  it('keeps the simple-migration rating when the rate outcome has no thread', async () => {
    const mutate = vi.fn<(payload: RatePayload) => Promise<RateMutationOutcome>>()
      .mockResolvedValue({ rate: undefined, refreshed: false })
    const rateMutation: DirectRateMutation = { mutate, isPending: false }
    const refetchBootstrap = vi.fn().mockResolvedValue(undefined)
    const { result } = renderHook(() => useDirectRatingHarness(rateMutation, refetchBootstrap), { wrapper: wrap() })

    await act(async () => {
      await result.current.rating.enterRatingView(THREAD.id, 4, {
        ...METADATA,
        issues_remaining: 0,
        total_issues: null,
      })
    })
    await act(async () => { await result.current.rating.handleSubmitRating(false) })
    expect(result.current.state.showSimpleMigration).toBe(true)

    await act(async () => {
      result.current.rating.handleSimpleMigrationComplete('5')
      await new Promise((resolve) => setTimeout(resolve, 25))
    })

    expect(mutate).toHaveBeenCalledTimes(1)
    expect(refetchBootstrap).not.toHaveBeenCalled()
    expect(result.current.state.errorMessage).toBe('')
  })
})
