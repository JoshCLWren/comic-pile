import { type ReactNode } from 'react'
import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useRate } from '../hooks/useRate'
import type { RateMutationOutcome } from '../hooks/useRate'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { queryClient } from '../query/queryClient'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import { rollBootstrapApi } from '../services/rollBootstrapApi'
import { ToastProvider } from '../contexts/ToastProvider'
import type { RatePayload, Thread } from '../types'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import { useRollRating } from '../pages/RollPage/useRollRating'
import type { ThreadMetadata } from '../pages/RollPage/types'

vi.mock('../services/protectedRollMutationApi', () => ({
  protectedRollMutationApi: { rate: vi.fn(), snooze: vi.fn(), skip: vi.fn(), bootstrap: vi.fn() },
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

const THREAD: Thread = {
  id: 1, title: 'Saga', issues_remaining: 4, total_issues: 10, queue_position: 2,
  status: 'active', is_blocked: false, blocking_reasons: [], last_activity_at: null,
  last_rating: null, notes: null, is_test: false, created_at: '2026-08-03T00:00:00Z',
}

const METADATA: ThreadMetadata = {
  id: 1, thread_id: 1, title: 'Saga', issues_remaining: 5, queue_position: 1,
  total_issues: 10, issue_id: 11, issue_number: '5', next_issue_id: 12, next_issue_number: '6',
}

function bootstrapState(overrides: Partial<RollBootstrapResponse> = {}): RollBootstrapResponse {
  return {
    user_id: 1,
    pending_thread_id: 1,
    last_rolled_result: 4,
    active_thread: {
      id: 1, title: 'Saga', issues_remaining: 5, total_issues: 10,
      queue_position: 1, issue_number: '5', last_rolled_result: 4,
    },
    roll_pool: [{ id: 1, title: 'Saga' }],
    snoozed_threads: [],
    snoozed_count: 0,
    pool_reason: 'ready',
    ...overrides,
  }
}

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
  mockedProtectedApi.rate.mockResolvedValue(THREAD)
  mockedBootstrapApi.get.mockResolvedValue(bootstrapState())
})

function useRateTransportHarness() {
  const bootstrap = useRollBootstrap()
  const rateMutation = useRate()
  const state = useRollPageState()
  const rating = useRollRating({
    state,
    rateMutation,
    refetchBootstrap: bootstrap.refetch,
  })
  return { bootstrap, rateMutation, state, rating }
}

async function enterRating(result: { current: { rating: { enterRatingView: (threadId: number | null, rolledResult?: number | null, metadata?: ThreadMetadata | null) => Promise<void> } } }) {
  await act(async () => { await result.current.rating.enterRatingView(THREAD.id, 4, METADATA) })
}

describe('Rate uses scoped-resource reconciliation (no bootstrap refetch)', () => {
  it('does not refetch bootstrap after a rating and makes no bootstrap transport call from rate', async () => {
    mockedBootstrapApi.get.mockResolvedValueOnce(bootstrapState())

    const { result } = renderHook(() => useRateTransportHarness(), { wrapper: wrap() })
    await waitFor(() => expect(result.current.bootstrap.data).not.toBeNull())
    const initialFetches = mockedBootstrapApi.get.mock.calls.length

    await enterRating(result)
    await act(async () => { await result.current.rating.handleSubmitRating(false) })
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 25)) })

    expect(mockedProtectedApi.rate).toHaveBeenCalledTimes(1)
    // No post-rate bootstrap refetch (scoped resources are reconciled instead).
    expect(mockedBootstrapApi.get.mock.calls.length - initialFetches).toBe(0)
    expect(result.current.state.errorMessage).toBe('')
  })

  it('rates a simple-migration thread without refetching bootstrap', async () => {
    mockedBootstrapApi.get.mockResolvedValueOnce(bootstrapState({ active_thread: null }))

    const { result } = renderHook(() => useRateTransportHarness(), { wrapper: wrap() })
    await waitFor(() => expect(result.current.bootstrap.data).not.toBeNull())
    const initialFetches = mockedBootstrapApi.get.mock.calls.length

    await act(async () => {
      await result.current.rating.enterRatingView(THREAD.id, 4, { ...METADATA, issues_remaining: 0, total_issues: null })
    })
    await act(async () => { await result.current.rating.handleSubmitRating(false) })
    expect(result.current.state.showSimpleMigration).toBe(true)
    expect(mockedProtectedApi.rate).not.toHaveBeenCalled()

    await act(async () => {
      result.current.rating.handleSimpleMigrationComplete('5')
      await new Promise((resolve) => setTimeout(resolve, 25))
    })

    expect(mockedProtectedApi.rate).toHaveBeenCalledTimes(1)
    expect(mockedBootstrapApi.get.mock.calls.length - initialFetches).toBe(0)
    expect(result.current.state.errorMessage).toBe('')
  })

  it('keeps the rating when scoped-resource refresh fails without repeating the mutation', async () => {
    const { refetchRollScopedResources } = await import('../query/cacheEffects')
    vi.mocked(refetchRollScopedResources).mockRejectedValueOnce(new Error('refresh unavailable'))
    mockedBootstrapApi.get.mockResolvedValueOnce(bootstrapState())

    const { result } = renderHook(() => useRateTransportHarness(), { wrapper: wrap() })
    await waitFor(() => expect(result.current.bootstrap.data).not.toBeNull())
    const initialFetches = mockedBootstrapApi.get.mock.calls.length

    await enterRating(result)
    await act(async () => {
      await result.current.rating.handleSubmitRating(false)
      await new Promise((resolve) => setTimeout(resolve, 25))
    })

    expect(mockedProtectedApi.rate).toHaveBeenCalledTimes(1)
    expect(mockedBootstrapApi.get.mock.calls.length - initialFetches).toBe(0)
    expect(result.current.state.errorMessage).toBe('')
  })
})

interface DirectRateMutation {
  mutate: (payload: RatePayload) => Promise<RateMutationOutcome>
  isPending: boolean
}

function useDirectRatingHarness(rateMutation: DirectRateMutation, refetchBootstrap: () => Promise<RollBootstrapResponse | undefined>) {
  const state = useRollPageState()
  const rating = useRollRating({ state, rateMutation, refetchBootstrap })
  return { state, rating }
}

describe('useRollRating consumes rate outcome without bootstrap refetch', () => {
  it('does not refetch bootstrap when rate returns refreshed outcome', async () => {
    const mutate = vi.fn<(payload: RatePayload) => Promise<RateMutationOutcome>>()
      .mockResolvedValue({ rate: THREAD, refreshed: true })
    const refetchBootstrap = vi.fn().mockResolvedValue(bootstrapState())

    const { result } = renderHook(() => useDirectRatingHarness({ mutate, isPending: false }, refetchBootstrap), { wrapper: wrap() })
    await enterRating(result)
    await act(async () => { await result.current.rating.handleSubmitRating(false) })

    expect(mutate).toHaveBeenCalledTimes(1)
    expect(refetchBootstrap).not.toHaveBeenCalled()
    expect(result.current.state.errorMessage).toBe('')
  })
})
