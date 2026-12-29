import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { NavigateFunction } from 'react-router-dom'
import { useRollActions } from '../pages/RollPage/useRollActions'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import { useRollPendingSelectionController } from '../state/rollPendingSelection'
import type { DiceFaceArt } from '../components/diceTypes'
import type { RollResponse } from '../types'

const faceArt: DiceFaceArt[] = Array.from({ length: 6 }, (_, index) => ({
  face: index + 1,
  issueId: index === 0 ? 0 : 100 + index,
  threadId: 900 + index,
  coverUrl: null,
  identityLabel: `Fixture ${index + 1}`,
}))

function rollResponse(threadOffset: number, result: number): RollResponse {
  return {
    thread_id: 900 + threadOffset,
    title: 'Fixture series',
    issues_remaining: 1,
    queue_position: 1,
    die_size: 6,
    result,
    offset: 0,
    snoozed_count: 0,
    issue_id: threadOffset === 0 ? 0 : 100 + threadOffset,
    issue_number: '1',
    next_issue_id: null,
    next_issue_number: null,
    total_issues: 1,
    reading_progress: null,
  }
}

describe('useRollActions selection animation playback', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    localStorage.clear()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('plays a pre-decided non-die result without waiting for a die settle', async () => {
    const response = rollResponse(2, 3)
    const rollMutation = { mutate: vi.fn().mockResolvedValue(response), isPending: false, refreshPoolAfterResult: vi.fn() }
    const enterRatingView = vi.fn<() => Promise<void>>().mockResolvedValue(undefined)

    const { result } = renderHook(() => {
      const state = useRollPageState()
      const pendingSelection = useRollPendingSelectionController(1)
      const actions = useRollActions({
        state,
        pendingSelection,
        // SAFETY: routing is never invoked by the activation paths exercised here.
        navigate: vi.fn() as NavigateFunction,
        mutations: {
          rollMutation,
          rerollMutation: { mutate: vi.fn(), isPending: false },
          setDieMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          snoozeMutation: { mutate: vi.fn(() => Promise.resolve({ response: undefined, refreshed: true, refreshError: null })), isPending: false },
          moveToFrontMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          moveToBackMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          shuffleQueueMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          unsnoozeMutation: { mutate: vi.fn(() => Promise.resolve({ ...response, restored: true })), isPending: false },
        },
        refetchRollPool: vi.fn(() => Promise.resolve()),
        enterRatingView,
        getFaceArt: () => null,
        getDieSides: () => 6,
        getPoolSize: () => 7,
        getSelectionAnimationPreference: () => 'auto',
        getSelectionAnimationUnlock: () => null,
        reducedMotion: false,
      })
      return { state, actions }
    })

    await act(async () => {
      result.current.actions.handleRoll()
      await Promise.resolve()
    })

    expect(rollMutation.mutate).toHaveBeenCalledTimes(1)
    expect(result.current.actions.selectionAnimation).toEqual({ id: 'wheel', reason: 'rotation' })
    expect(result.current.actions.spin).toBeNull()
    expect(enterRatingView).not.toHaveBeenCalled()

    await act(async () => {
      vi.advanceTimersByTime(1800)
    })

    expect(enterRatingView).toHaveBeenCalledWith(902, 3, response)
  })

  it('keeps the existing die path for supported die-matching pool sizes', async () => {
    const response = rollResponse(2, 3)
    const rollMutation = { mutate: vi.fn().mockResolvedValue(response), isPending: false, refreshPoolAfterResult: vi.fn() }
    const enterRatingView = vi.fn<() => Promise<void>>().mockResolvedValue(undefined)

    const { result } = renderHook(() => {
      const state = useRollPageState()
      const pendingSelection = useRollPendingSelectionController(1)
      const actions = useRollActions({
        state,
        pendingSelection,
        // SAFETY: routing is never invoked by the activation paths exercised here.
        navigate: vi.fn() as NavigateFunction,
        mutations: {
          rollMutation,
          rerollMutation: { mutate: vi.fn(), isPending: false },
          setDieMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          snoozeMutation: { mutate: vi.fn(() => Promise.resolve({ response: undefined, refreshed: true, refreshError: null })), isPending: false },
          moveToFrontMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          moveToBackMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          shuffleQueueMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          unsnoozeMutation: { mutate: vi.fn(() => Promise.resolve({ ...response, restored: true })), isPending: false },
        },
        refetchRollPool: vi.fn(() => Promise.resolve()),
        enterRatingView,
        getFaceArt: () => faceArt,
        getDieSides: () => 6,
        getPoolSize: () => 6,
        getSelectionAnimationPreference: () => 'auto',
        getSelectionAnimationUnlock: () => null,
        reducedMotion: false,
      })
      return { state, actions }
    })

    await act(async () => {
      result.current.actions.handleRoll()
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(result.current.actions.selectionAnimation).toEqual({ id: 'die', reason: 'die-matching-pool' })
    expect(result.current.actions.spin).not.toBeNull()
    expect(enterRatingView).not.toHaveBeenCalled()
  })

  it('clears stale non-die choice when a second roll is pending', async () => {
    const first = rollResponse(2, 3)
    const second = rollResponse(1, 2)
    let resolveSecond!: (value: ReturnType<typeof rollResponse>) => void
    const secondPromise = new Promise<ReturnType<typeof rollResponse>>((resolve) => { resolveSecond = resolve })
    const rollMutation = { mutate: vi.fn().mockResolvedValueOnce(first).mockReturnValueOnce(secondPromise), isPending: false, refreshPoolAfterResult: vi.fn() }
    const enterRatingView = vi.fn<() => Promise<void>>().mockResolvedValue(undefined)
    let poolSize = 7

    const { result } = renderHook(() => {
      const state = useRollPageState()
      const pendingSelection = useRollPendingSelectionController(1)
      const actions = useRollActions({
        state,
        pendingSelection,
        // SAFETY: routing is never invoked by the activation paths exercised here.
        navigate: vi.fn() as NavigateFunction,
        mutations: {
          rollMutation,
          rerollMutation: { mutate: vi.fn(), isPending: false },
          setDieMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          snoozeMutation: { mutate: vi.fn(() => Promise.resolve({ response: undefined, refreshed: true, refreshError: null })), isPending: false },
          moveToFrontMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          moveToBackMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          shuffleQueueMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          unsnoozeMutation: { mutate: vi.fn(() => Promise.resolve({ ...first, restored: true })), isPending: false },
        },
        refetchRollPool: vi.fn(() => Promise.resolve()),
        enterRatingView,
        getFaceArt: () => faceArt,
        getDieSides: () => 6,
        getPoolSize: () => poolSize,
        getSelectionAnimationPreference: () => 'auto',
        getSelectionAnimationUnlock: () => null,
        reducedMotion: false,
      })
      return { state, actions }
    })

    // First roll: 7-item pool chooses the wheel.
    await act(async () => {
      result.current.actions.handleRoll()
      await Promise.resolve()
    })
    expect(result.current.actions.selectionAnimation).toEqual({ id: 'wheel', reason: 'rotation' })

    await act(async () => {
      vi.advanceTimersByTime(1800)
    })
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(result.current.state.isRolling).toBe(false)

    // Return from the rating view so the roll guard resets like the real page.
    act(() => { result.current.state.setIsRatingView(true) })
    act(() => { result.current.state.setIsRatingView(false) })

    // Second roll: pool is now a die-matching size, but the offer is held.
    poolSize = 6
    await act(async () => {
      result.current.actions.handleRoll()
      await Promise.resolve()
    })

    // While waiting for the fresh response, no stale wheel should be shown.
    expect(result.current.state.isRolling).toBe(true)
    expect(result.current.actions.selectionAnimation).toBeNull()

    await act(async () => {
      resolveSecond(second)
      await Promise.resolve()
      await Promise.resolve()
    })

    expect(result.current.actions.selectionAnimation).toEqual({ id: 'die', reason: 'die-matching-pool' })
  })

  it('reveals a non-die result after a short reduced-motion settle', async () => {
    const response = rollResponse(2, 3)
    const rollMutation = { mutate: vi.fn().mockResolvedValue(response), isPending: false, refreshPoolAfterResult: vi.fn() }
    const enterRatingView = vi.fn<() => Promise<void>>().mockResolvedValue(undefined)

    const { result } = renderHook(() => {
      const state = useRollPageState()
      const pendingSelection = useRollPendingSelectionController(1)
      const actions = useRollActions({
        state,
        pendingSelection,
        // SAFETY: routing is never invoked by the activation paths exercised here.
        navigate: vi.fn() as NavigateFunction,
        mutations: {
          rollMutation,
          rerollMutation: { mutate: vi.fn(), isPending: false },
          setDieMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          snoozeMutation: { mutate: vi.fn(() => Promise.resolve({ response: undefined, refreshed: true, refreshError: null })), isPending: false },
          moveToFrontMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          moveToBackMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          shuffleQueueMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          unsnoozeMutation: { mutate: vi.fn(() => Promise.resolve({ ...response, restored: true })), isPending: false },
        },
        refetchRollPool: vi.fn(() => Promise.resolve()),
        enterRatingView,
        getFaceArt: () => null,
        getDieSides: () => 6,
        getPoolSize: () => 7,
        getSelectionAnimationPreference: () => 'auto',
        getSelectionAnimationUnlock: () => null,
        reducedMotion: true,
      })
      return { state, actions }
    })

    await act(async () => {
      result.current.actions.handleRoll()
      await Promise.resolve()
    })

    // Reduced motion keeps the static drawn card visible for a short settle so
    // the result is observable before the rating view takes over (#8123).
    expect(result.current.actions.selectionAnimation).toEqual({ id: 'wheel', reason: 'rotation' })
    expect(enterRatingView).not.toHaveBeenCalled()
    expect(result.current.state.isRolling).toBe(true)

    await act(async () => {
      vi.advanceTimersByTime(150)
    })

    expect(enterRatingView).toHaveBeenCalledWith(902, 3, response)
    expect(result.current.state.isRolling).toBe(false)
  })

  it('keeps the die path when Roll Again runs on a non-die pool', async () => {
    const first = rollResponse(2, 3)
    const reroll = { ...rollResponse(1, 2), thread_id: 901, issue_id: 101 }
    const rerollMutation = { mutate: vi.fn().mockResolvedValue(reroll), isPending: false }
    const enterRatingView = vi.fn<() => Promise<void>>().mockResolvedValue(undefined)

    const { result } = renderHook(() => {
      const state = useRollPageState()
      const pendingSelection = useRollPendingSelectionController(1)
      const actions = useRollActions({
        state,
        pendingSelection,
        // SAFETY: routing is never invoked by the activation paths exercised here.
        navigate: vi.fn() as NavigateFunction,
        mutations: {
          rollMutation: { mutate: vi.fn().mockResolvedValue(first), isPending: false, refreshPoolAfterResult: vi.fn() },
          rerollMutation,
          setDieMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          snoozeMutation: { mutate: vi.fn(() => Promise.resolve({ response: undefined, refreshed: true, refreshError: null })), isPending: false },
          moveToFrontMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          moveToBackMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          shuffleQueueMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
          unsnoozeMutation: { mutate: vi.fn(() => Promise.resolve({ ...first, restored: true })), isPending: false },
        },
        refetchRollPool: vi.fn(() => Promise.resolve()),
        enterRatingView,
        getFaceArt: () => faceArt,
        getDieSides: () => 6,
        getPoolSize: () => 7,
        getSelectionAnimationPreference: () => 'auto',
        getSelectionAnimationUnlock: () => null,
        reducedMotion: false,
      })
      return { state, actions }
    })

    act(() => {
      result.current.state.setIsRatingView(true)
    })

    await act(async () => {
      await result.current.actions.handleReroll(902)
    })

    expect(rerollMutation.mutate).toHaveBeenCalledWith(902)
    expect(result.current.actions.selectionAnimation).toEqual({ id: 'die', reason: 'die-matching-pool' })
    expect(result.current.actions.spin).not.toBeNull()
  })
})
