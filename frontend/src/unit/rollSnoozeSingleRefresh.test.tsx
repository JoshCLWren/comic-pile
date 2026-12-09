/**
 * Issue #4141 — a successful Snooze must own exactly one authoritative
 * scoped refresh (die-state, eligible ids, cards). These tests compose the
 * real snooze mutation, a live scoped die-state observer, and each Roll
 * caller (rating view and pool action sheet) so the assertion counts actual
 * scoped refetches instead of a stubbed refetch callback.
 */
import { type ReactNode } from 'react'
import { act, renderHook, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
import type { NavigateFunction } from 'react-router-dom'
import { ToastProvider } from '../contexts/ToastProvider'
import { useSnooze } from '../hooks/useSnooze'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import { useRollSnooze } from '../pages/RollPage/useRollSnooze'
import { useRollActions } from '../pages/RollPage/useRollActions'
import { invalidateRollResourcesAfterSnooze } from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'
import type { RollPoolThread } from '../types/rollPool'
import type { RatingThread } from '../pages/RollPage/types'

const PENDING_THREAD_ID = 8

/** A committed Roll Again response: the stepped die and the new offer. */
const COMMITTED_SNOOZE = {
  current_die: 8,
  pending_thread_id: 9,
  reading_mode_suggested: false,
  correction: null,
}

function ratingThread(id: number): RatingThread {
  return {
    id,
    title: `Series ${id}`,
    issues_remaining: 3,
    queue_position: 1,
    total_issues: 6,
    reading_progress: null,
    issue_id: null,
    issue_number: null,
    next_issue_id: null,
    next_issue_number: null,
    last_rolled_result: null,
  }
}

function pooledThread(id: number): RollPoolThread {
  return { id, title: `Series ${id}` }
}

/** Resolve after a macrotask so any deferred caller refresh would have fired. */
function afterMacrotask<T>(value: T): Promise<T> {
  return new Promise((resolve) => {
    setTimeout(() => resolve(value), 0)
  })
}

let dieStateFetches = 0
let dieStateShouldFail = false

function makeApis() {
  return {
    protectedApi: { rate: vi.fn(), snooze: vi.fn(), scopedSnapshot: vi.fn() },
    cacheEffects: {
      applyRatedThreadCache: vi.fn(),
      // The real pass: it is what refetches the scoped observer below.
      invalidateRollResourcesAfterSnooze,
    },
  }
}

type Apis = ReturnType<typeof makeApis>

function DieStateObserver() {
  useQuery({
    queryKey: queryKeys.roll.dieState(),
    queryFn: async () => {
      dieStateFetches += 1
      if (dieStateShouldFail) throw new Error('die-state unavailable')
      return { die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null }
    },
    retry: false,
    staleTime: 0,
  })
  return null
}

function renderSnoozeFlow(apis: Apis) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>
      <ToastProvider>
        <DieStateObserver />
        {children}
      </ToastProvider>
    </QueryClientProvider>
  )

  const onRefreshFailed = vi.fn()
  const onSnoozeRefreshFailed = vi.fn()

  const rendered = renderHook(() => {
    const state = useRollPageState()
    const snoozeMutation = useSnooze(apis)

    const snooze = useRollSnooze({
      state,
      snoozeMutation,
      unsnoozeMutation: { mutate: vi.fn().mockResolvedValue({}) },
      onRefreshFailed,
    })

    const actions = useRollActions({
      state,
      pendingSelection: {
        threadId: PENDING_THREAD_ID,
        issueId: null,
        title: null,
        issueNumber: null,
        nextIssueId: null,
        nextIssueNumber: null,
        result: null,
        issuesRemaining: null,
        queuePosition: null,
        totalIssues: null,
        readingProgress: null,
      },
      snoozedThreadIds: [],
      rollPool: [pooledThread(PENDING_THREAD_ID)],
      // SAFETY: the snooze path never navigates; the stub only satisfies the routing prop.
      navigate: vi.fn() as NavigateFunction,
      mutations: {
        setDieMutation: { mutate: vi.fn().mockResolvedValue(undefined), isPending: false },
        rollMutation: { mutate: vi.fn(), isPending: false },
        snoozeMutation,
        moveToFrontMutation: { mutate: vi.fn().mockResolvedValue(undefined), isPending: false },
        moveToBackMutation: { mutate: vi.fn().mockResolvedValue(undefined), isPending: false },
        unsnoozeMutation: { mutate: vi.fn().mockResolvedValue({}), isPending: false },
        shuffleQueueMutation: { mutate: vi.fn().mockResolvedValue(undefined), isPending: false },
      },
      enterRatingView: vi.fn().mockResolvedValue(undefined),
      onSnoozeRefreshFailed,
    })

    return { state, snooze, actions }
  }, { wrapper })

  return { rendered, onRefreshFailed, onSnoozeRefreshFailed }
}

async function settleInitialObserver(): Promise<void> {
  await waitFor(() => expect(dieStateFetches).toBeGreaterThanOrEqual(1))
  dieStateFetches = 0
}

describe('successful Roll snooze issues one authoritative scoped refresh', () => {
  it('rating view: one snooze request and one scoped refetch across a macrotask', async () => {
    dieStateShouldFail = false
    const apis = makeApis()
    apis.protectedApi.snooze.mockImplementation(() => afterMacrotask(COMMITTED_SNOOZE))
    const { rendered } = renderSnoozeFlow(apis)
    await settleInitialObserver()

    act(() => {
      rendered.result.current.state.setActiveRatingThread(ratingThread(PENDING_THREAD_ID))
      rendered.result.current.state.setIsRatingView(true)
    })

    await act(async () => {
      await rendered.result.current.snooze.handleSnooze()
    })
    await act(async () => {
      await afterMacrotask(null)
    })

    expect(apis.protectedApi.snooze).toHaveBeenCalledTimes(1)
    expect(dieStateFetches).toBe(1)
  })

  it('action sheet: one snooze request and one scoped refetch across a macrotask', async () => {
    dieStateShouldFail = false
    const apis = makeApis()
    apis.protectedApi.snooze.mockImplementation(() => afterMacrotask(COMMITTED_SNOOZE))
    const { rendered } = renderSnoozeFlow(apis)
    await settleInitialObserver()

    act(() => {
      rendered.result.current.state.setSelectedThread(pooledThread(PENDING_THREAD_ID))
    })

    await act(async () => {
      await rendered.result.current.actions.handleAction('snooze')
    })
    await act(async () => {
      await afterMacrotask(null)
    })

    expect(apis.protectedApi.snooze).toHaveBeenCalledTimes(1)
    expect(dieStateFetches).toBe(1)
  })

  it('rating view: an exhausted refresh is reported and never retried by the caller', async () => {
    const apis = makeApis()
    apis.protectedApi.snooze.mockImplementation(() => afterMacrotask(COMMITTED_SNOOZE))
    const { rendered, onRefreshFailed } = renderSnoozeFlow(apis)
    await settleInitialObserver()
    dieStateShouldFail = true

    act(() => {
      rendered.result.current.state.setActiveRatingThread(ratingThread(PENDING_THREAD_ID))
      rendered.result.current.state.setIsRatingView(true)
    })

    await act(async () => {
      await rendered.result.current.snooze.handleSnooze()
    })
    await act(async () => {
      await afterMacrotask(null)
    })

    expect(apis.protectedApi.snooze).toHaveBeenCalledTimes(1)
    // The bounded scoped refresh (two attempts) is the only refresh the snooze owns.
    expect(dieStateFetches).toBe(2)
    expect(onRefreshFailed).toHaveBeenCalledTimes(1)
    dieStateShouldFail = false
  })

  it('action sheet: an exhausted refresh is reported and never retried by the caller', async () => {
    const apis = makeApis()
    apis.protectedApi.snooze.mockImplementation(() => afterMacrotask(COMMITTED_SNOOZE))
    const { rendered, onSnoozeRefreshFailed } = renderSnoozeFlow(apis)
    await settleInitialObserver()
    dieStateShouldFail = true

    act(() => {
      rendered.result.current.state.setSelectedThread(pooledThread(PENDING_THREAD_ID))
    })

    await act(async () => {
      await rendered.result.current.actions.handleAction('snooze')
    })
    await act(async () => {
      await afterMacrotask(null)
    })

    expect(apis.protectedApi.snooze).toHaveBeenCalledTimes(1)
    expect(dieStateFetches).toBe(2)
    expect(onSnoozeRefreshFailed).toHaveBeenCalledTimes(1)
    dieStateShouldFail = false
  })
})
