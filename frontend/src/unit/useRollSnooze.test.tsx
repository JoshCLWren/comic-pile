import { renderHook, act } from '../test/renderWithQueryClient'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useRollSnooze } from '../pages/RollPage/useRollSnooze'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import type { SnoozeMutationOutcome } from '../hooks/useSnooze'
import type { RatingThread } from '../pages/RollPage/types'
import type { RollResponse } from '../types'
import {
  clearRollPendingSelection,
  readRollPendingSelection,
  useRollPendingSelectionController,
  writeRollPendingSelection,
} from '../state/rollPendingSelection'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'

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

function nextOffer(): RollResponse {
  return {
    thread_id: 9,
    title: 'Next Series',
    issues_remaining: 2,
    queue_position: 2,
    die_size: 8,
    result: 1,
    offset: 0,
    snoozed_count: 1,
    issue_id: null,
    issue_number: null,
    next_issue_id: null,
    next_issue_number: null,
    total_issues: 6,
    reading_progress: null,
  }
}

function committedOutcome(): SnoozeMutationOutcome {
  return {
    response: {
      current_die: 12,
      pending_thread_id: null,
      reading_mode_suggested: false,
      correction: null,
    },
    refreshed: true,
    refreshError: null,
  }
}

function renderRollSnooze(
  mutate: (expectedPendingThreadId?: number) => Promise<SnoozeMutationOutcome>,
  options: { threadId?: number; onRefreshFailed?: (refreshError: unknown) => void } = {},
) {
  const { threadId = 7, onRefreshFailed } = options
  const refetchRollPool = vi.fn().mockResolvedValue(undefined)

  const { result } = renderHook(() => {
    const state = useRollPageState()

    const snooze = useRollSnooze({
      state,
      snoozeMutation: { mutate },
      unsnoozeMutation: { mutate: vi.fn().mockResolvedValue({}) },
      refetchRollPool,
      onRefreshFailed,
    })

    return { state, snooze }
  })

  act(() => {
    result.current.state.setActiveRatingThread(ratingThread(threadId))
    result.current.state.setIsRatingView(true)
    result.current.state.setIsRolling(true)
  })

  return { result, refetchRollPool }
}

describe('useRollSnooze', () => {
  beforeEach(() => {
    globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
    globalThis.sessionStorage.clear()
    localStorage.clear()
  })

  it('does not refetch the pool after a successful snooze', async () => {
    const mutate = vi.fn().mockResolvedValue(committedOutcome())
    const { result, refetchRollPool } = renderRollSnooze(mutate)

    await act(async () => {
      await result.current.snooze.handleSnooze()
    })

    expect(mutate).toHaveBeenCalledWith(7)
    // The successful mutation owns the single authoritative refresh.
    expect(refetchRollPool).not.toHaveBeenCalled()
    expect(result.current.state.isRolling).toBe(false)
    expect(result.current.state.isRatingView).toBe(false)
    expect(result.current.state.activeRatingThread).toBeNull()
  })

  it('clears the rating view only after the mutation resolves', async () => {
    let resolveMutate: (outcome: SnoozeMutationOutcome) => void = () => {}
    const mutate = vi.fn(
      () => new Promise<SnoozeMutationOutcome>((resolve) => {
        resolveMutate = resolve
      }),
    )
    const { result, refetchRollPool } = renderRollSnooze(mutate, { threadId: 42 })

    let request: Promise<void> = Promise.resolve()
    act(() => {
      request = result.current.snooze.handleSnooze()
    })

    // Before the mutation resolves the reader still owns the rating view.
    expect(result.current.state.isRatingView).toBe(true)
    expect(result.current.state.isRolling).toBe(true)

    await act(async () => {
      resolveMutate(committedOutcome())
      await request
    })

    expect(result.current.state.isRatingView).toBe(false)
    expect(result.current.state.isRolling).toBe(false)
    expect(refetchRollPool).not.toHaveBeenCalled()
  })

  it('reports an exhausted authoritative refresh instead of closing silently', async () => {
    const refreshFailure = new Error("pool unavailable")
    const mutate = vi.fn().mockResolvedValue({
      response: {
        current_die: 12,
        pending_thread_id: null,
        reading_mode_suggested: false,
        correction: null,
      },
      refreshed: false,
      refreshError: refreshFailure,
    } satisfies SnoozeMutationOutcome)
    const onRefreshFailed = vi.fn()
    const { result } = renderRollSnooze(mutate, { onRefreshFailed })

    await act(async () => {
      await result.current.snooze.handleSnooze()
    })

    // The snooze committed, so the rating view closes...
    expect(result.current.state.isRatingView).toBe(false)
    // ...but the stale pool/pending state is never silent.
    expect(onRefreshFailed).toHaveBeenCalledWith(refreshFailure)
  })

  it('exposes the refresh-only retry without repeating the snooze', async () => {
    const retryRefresh = vi.fn().mockResolvedValue(true)
    const mutate = vi.fn().mockResolvedValue(committedOutcome())
    const { result } = renderHook(() => useRollSnooze({
      state: useRollPageState(),
      snoozeMutation: { mutate, retryRefresh },
      unsnoozeMutation: { mutate: vi.fn().mockResolvedValue({}) },
      refetchRollPool: vi.fn().mockResolvedValue(undefined),
    }))

    await act(async () => {
      await result.current.retryRefresh?.()
    })

    expect(retryRefresh).toHaveBeenCalledTimes(1)
    expect(mutate).not.toHaveBeenCalled()
  })

  it('rerolls through the Rust offer and refreshes the next offer', async () => {
    const reroll = vi.fn().mockResolvedValue(nextOffer())
    const refetchRollPool = vi.fn().mockResolvedValue(undefined)
    const { result } = renderHook(() => {
      const state = useRollPageState()
      const snooze = useRollSnooze({
        state,
        snoozeMutation: { mutate: vi.fn() },
        unsnoozeMutation: { mutate: vi.fn().mockResolvedValue({}) },
        rerollMutation: { mutate: reroll },
        refetchRollPool,
      })
      return { state, snooze }
    })

    act(() => {
      result.current.state.setActiveRatingThread(ratingThread(7))
      result.current.state.setIsRatingView(true)
      result.current.state.setIsRolling(true)
    })

    await act(async () => {
      await result.current.snooze.handleReroll()
    })

    expect(reroll).toHaveBeenCalledTimes(1)
    expect(reroll).toHaveBeenCalledWith(7)
    expect(refetchRollPool).toHaveBeenCalledTimes(1)
    expect(result.current.state.isRatingView).toBe(false)
    expect(result.current.state.activeRatingThread).toBeNull()
  })

  it('enters the next offer from the response instead of refetching', async () => {
    const response = nextOffer()
    const reroll = vi.fn().mockResolvedValue(response)
    const enterRatingView = vi.fn().mockResolvedValue(undefined)
    const refetchRollPool = vi.fn()
    const { result } = renderHook(() => {
      const state = useRollPageState()
      const snooze = useRollSnooze({
        state,
        snoozeMutation: { mutate: vi.fn() },
        unsnoozeMutation: { mutate: vi.fn().mockResolvedValue({}) },
        rerollMutation: { mutate: reroll },
        enterRatingView,
        refetchRollPool,
      })
      return { state, snooze }
    })

    act(() => {
      result.current.state.setActiveRatingThread(ratingThread(7))
      result.current.state.setIsRatingView(true)
    })

    await act(async () => {
      await result.current.snooze.handleReroll()
    })

    expect(reroll).toHaveBeenCalledTimes(1)
    expect(reroll).toHaveBeenCalledWith(7)
    expect(enterRatingView).toHaveBeenCalledWith(
      response.thread_id,
      response.result,
      response,
    )
    expect(refetchRollPool).not.toHaveBeenCalled()
  })

  it('names the stored pending selection when no rating thread is active', async () => {
    const reroll = vi.fn().mockResolvedValue(nextOffer())
    const refetchRollPool = vi.fn().mockResolvedValue(undefined)
    writeRollPendingSelection(null, { threadId: 11, issueId: 110, title: 'Stored series', result: 2 })
    try {
      const { result } = renderHook(() => {
        const state = useRollPageState()
        const pendingSelection = useRollPendingSelectionController(null)
        const snooze = useRollSnooze({
          state,
          snoozeMutation: { mutate: vi.fn() },
          unsnoozeMutation: { mutate: vi.fn().mockResolvedValue({}) },
          rerollMutation: { mutate: reroll },
          pendingSelection,
          refetchRollPool,
        })
        return { state, snooze }
      })

      // No active rating thread: the reroll falls back to the browser-owned
      // pending selection so Roll Again still names the offer it passes.
      await act(async () => {
        await result.current.snooze.handleReroll()
      })

      expect(reroll).toHaveBeenCalledTimes(1)
      expect(reroll).toHaveBeenCalledWith(11)
    } finally {
      clearRollPendingSelection(null)
    }
  })

  it('prefers the active rating thread over the stored pending selection', async () => {
    const reroll = vi.fn().mockResolvedValue(nextOffer())
    const refetchRollPool = vi.fn().mockResolvedValue(undefined)
    writeRollPendingSelection(null, { threadId: 11, issueId: 110, title: 'Stored series', result: 2 })
    try {
      const { result } = renderHook(() => {
        const state = useRollPageState()
        const pendingSelection = useRollPendingSelectionController(null)
        const snooze = useRollSnooze({
          state,
          snoozeMutation: { mutate: vi.fn() },
          unsnoozeMutation: { mutate: vi.fn().mockResolvedValue({}) },
          rerollMutation: { mutate: reroll },
          pendingSelection,
          refetchRollPool,
        })
        return { state, snooze }
      })

      act(() => {
        result.current.state.setActiveRatingThread(ratingThread(7))
      })

      await act(async () => {
        await result.current.snooze.handleReroll()
      })

      expect(reroll).toHaveBeenCalledTimes(1)
      expect(reroll).toHaveBeenCalledWith(7)
    } finally {
      clearRollPendingSelection(null)
    }
  })

  function renderLostReroll(nextLastRollThreadId: number | null) {
    const timeout = Object.assign(new Error('timeout of 10000ms exceeded'), {
      code: 'ECONNABORTED',
    })
    const reroll = vi.fn().mockRejectedValue(timeout)
    const refetchRollPool = vi.fn().mockResolvedValue(undefined)
    const priorRoll = { thread_id: 7, issue_id: 70, issue_number: '1', result: 3, die: 6, rolled_at: '2026-12-11T10:00:00.000Z' }
    queryClient.setQueryData(queryKeys.roll.dieState(), { die: 6, ladder: [4, 6, 8], default_die: 6, last_roll: priorRoll })
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries').mockImplementation(async (filters) => {
      // The scoped die-state refetch reports the newest roll event.
      if (nextLastRollThreadId !== null && filters?.queryKey?.[1] === 'die-state') {
        queryClient.setQueryData(queryKeys.roll.dieState(), {
          die: 8,
          ladder: [4, 6, 8],
          default_die: 6,
          last_roll: { ...priorRoll, thread_id: nextLastRollThreadId, rolled_at: '2026-12-11T10:05:00.000Z' },
        })
      }
    })
    const enterRatingView = vi.fn().mockResolvedValue(undefined)
    writeRollPendingSelection(null, { threadId: 7, issueId: 70, title: 'Passed series', result: 3 })
    const rendered = renderHook(() => {
      const state = useRollPageState()
      const pendingSelection = useRollPendingSelectionController(null)
      const snooze = useRollSnooze({
        state,
        snoozeMutation: { mutate: vi.fn() },
        unsnoozeMutation: { mutate: vi.fn() },
        rerollMutation: { mutate: reroll },
        refetchRollPool,
        enterRatingView,
        pendingSelection,
      })
      return { state, snooze }
    })
    act(() => {
      rendered.result.current.state.setActiveRatingThread(ratingThread(7))
      rendered.result.current.state.setIsRatingView(true)
    })
    const cleanup = () => {
      invalidateSpy.mockRestore()
      queryClient.removeQueries({ queryKey: queryKeys.roll.dieState() })
      clearRollPendingSelection(null)
    }
    return { ...rendered, reroll, refetchRollPool, invalidateSpy, enterRatingView, cleanup }
  }

  it('reconciles a committed Roll Again when both responses are lost', async () => {
    const lost = renderLostReroll(9)
    try {
      await act(async () => {
        await lost.result.current.snooze.handleReroll()
      })

      expect(lost.reroll).toHaveBeenCalledWith(7)
      // Recovery refetches scoped resources (no bootstrap endpoint).
      expect(lost.invalidateSpy).toHaveBeenCalledWith(
        { queryKey: queryKeys.roll.dieState(), exact: true },
        { throwOnError: true },
      )
      expect(lost.invalidateSpy).toHaveBeenCalledWith({ queryKey: queryKeys.roll.issueCardsAll() })
      expect(lost.refetchRollPool).not.toHaveBeenCalled()
      expect(globalThis.document.cookie).toContain('%5B7%5D')
      // The stored selection named the passed series; it is cleared, not reopened.
      expect(readRollPendingSelection(null)).toBeNull()
      expect(lost.enterRatingView).not.toHaveBeenCalled()
      expect(lost.result.current.state.isRatingView).toBe(false)
      expect(lost.result.current.state.errorMessage).toBe('')
    } finally {
      lost.cleanup()
    }
  })

  it('keeps the selection and reports the failure when no new roll event proves the lost Roll Again', async () => {
    const lost = renderLostReroll(null)
    try {
      await act(async () => {
        await lost.result.current.snooze.handleReroll()
      })

      expect(globalThis.document.cookie).not.toContain('%5B7%5D')
      expect(readRollPendingSelection(null)?.threadId).toBe(7)
      expect(lost.result.current.state.errorMessage).not.toBe('')
    } finally {
      lost.cleanup()
    }
  })

  it('unsnoozes through the mutation, which owns the refresh', async () => {
    const unsnooze = vi.fn().mockResolvedValue({})
    const refetchRollPool = vi.fn().mockResolvedValue(undefined)
    const { result } = renderHook(() => useRollSnooze({
      state: useRollPageState(),
      snoozeMutation: { mutate: vi.fn() },
      unsnoozeMutation: { mutate: unsnooze },
      refetchRollPool,
    }))

    await act(async () => {
      await result.current.handleUnsnooze(8)
    })

    expect(unsnooze).toHaveBeenCalledWith(8)
    expect(refetchRollPool).not.toHaveBeenCalled()
  })

  it('shows a visible error when unsnooze fails and does not refresh', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    const refetchRollPool = vi.fn().mockResolvedValue(undefined)
    const { result } = renderHook(() => {
      const state = useRollPageState()
      const snooze = useRollSnooze({
        state,
        snoozeMutation: { mutate: vi.fn() },
        unsnoozeMutation: { mutate: vi.fn().mockRejectedValue(new Error('unsnooze unavailable')) },
        refetchRollPool,
      })
      return { state, snooze }
    })

    await act(async () => {
      await result.current.snooze.handleUnsnooze(8)
    })

    expect(result.current.state.errorMessage).toContain('unsnooze unavailable')
    expect(refetchRollPool).not.toHaveBeenCalled()
    errorSpy.mockRestore()
  })
})
