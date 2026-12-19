/**
 * #7388 — The resolved settle is acknowledged before Rate opens.
 *
 * These cases verify that acknowledgement and reveal only accept the live
 * token and landed face, and that Rate opens only on the later reveal.
 */
import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { NavigateFunction } from 'react-router-dom'
import { useRollActions } from '../pages/RollPage/useRollActions'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import {
  useRollPendingSelectionController,
  writeRollPendingSelection,
} from '../state/rollPendingSelection'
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

interface Harness {
  unmount: () => void
  result: {
    current: {
      state: ReturnType<typeof useRollPageState>
      actions: ReturnType<typeof useRollActions>
    }
  }
  roll: RollMock
  enterRatingView: EnterRatingMock
}

type RollMock = ReturnType<typeof vi.fn<() => Promise<RollResponse>>>
type EnterRatingMock = ReturnType<typeof vi.fn<() => Promise<void>>>

function renderActions(
  roll: RollMock,
  enterRatingView: EnterRatingMock,
  options: { reducedMotion?: boolean; pendingThreadId?: number | null; faces?: DiceFaceArt[] } = {},
): Harness {
  // The pending shortcut reads the browser-owned selection (#6493), seeded
  // here exactly as a prior offer in another tab/session would seed it.
  if (options.pendingThreadId != null) {
    writeRollPendingSelection(1, {
      threadId: options.pendingThreadId,
      issueId: 901,
      title: 'Fixture series',
    })
  }
  const result = renderHook(() => {
    const state = useRollPageState()
    const pendingSelection = useRollPendingSelectionController(1)
    const actions = useRollActions({
      state,
      pendingSelection,
      // SAFETY: routing is never invoked by the activation paths exercised here.
      navigate: vi.fn() as NavigateFunction,
      mutations: {
        setDieMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        rollMutation: { mutate: roll, isPending: false },
        rerollMutation: { mutate: vi.fn(), isPending: false },
        snoozeMutation: {
          mutate: vi.fn(() => Promise.resolve({ response: undefined, refreshed: true, refreshError: null })),
          isPending: false,
        },
        moveToFrontMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        moveToBackMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        shuffleQueueMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        unsnoozeMutation: { mutate: vi.fn((_threadId: number) => Promise.resolve({ ...rollResponse(1, 1), restored: true })), isPending: false },
      },
      refetchRollPool: vi.fn(() => Promise.resolve()),
      enterRatingView,
      getFaceArt: () => options.faces ?? faceArt,
      getDieSides: () => 6,
      reducedMotion: options.reducedMotion ?? false,
    })
    return { state, actions }
  })
  return { result: result.result, roll, enterRatingView, unmount: result.unmount }
}

async function flushMicrotasks(): Promise<void> {
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
  })
}

describe('resolved roll settle acknowledgement (#7388)', () => {
  beforeEach(() => { vi.useFakeTimers(); localStorage.clear() })
  afterEach(() => { vi.useRealTimers() })

  it('acknowledges the resolved settle without opening Rate', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(3, 2)))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    const token = result.current.actions.spin?.token ?? 0
    expect(result.current.actions.isResolvingSettle(token)).toBe(true)
    expect(result.current.state.isRolling).toBe(true)

    act(() => { expect(result.current.actions.acknowledgeResolvedSettle(token, 4)).toBe(true) })
    expect(result.current.state.isRolling).toBe(false)
    expect(result.current.state.rolledResult).toBe(4)
    expect(enterRatingView).not.toHaveBeenCalled()
  })

  it('rejects an acknowledgement for a wrong token or face', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(3, 2)))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    const token = result.current.actions.spin?.token ?? 0

    let wrongToken = true
    let wrongFace = true
    act(() => {
      wrongToken = result.current.actions.acknowledgeResolvedSettle(token + 1, 4)
      wrongFace = result.current.actions.acknowledgeResolvedSettle(token, 5)
    })
    expect(wrongToken).toBe(false)
    expect(wrongFace).toBe(false)
    expect(result.current.state.isRolling).toBe(true)
    expect(result.current.state.rolledResult).toBeNull()
    expect(enterRatingView).not.toHaveBeenCalled()
  })

  it('reveals only the acknowledged settle and ends rolling before Rate opens', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(3, 2)))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    const token = result.current.actions.spin?.token ?? 0

    // A reveal for a face that never settled is rejected instead of opening Rate.
    act(() => { result.current.actions.revealResolvedSettle(token, 5) })
    expect(enterRatingView).not.toHaveBeenCalled()
    expect(result.current.state.isRolling).toBe(true)

    // The acknowledgement ends rolling without opening Rate...
    act(() => { expect(result.current.actions.acknowledgeResolvedSettle(token, 4)).toBe(true) })
    expect(result.current.state.isRolling).toBe(false)
    expect(enterRatingView).not.toHaveBeenCalled()

    // ...and only the later reveal (after the presentation pause) opens it.
    act(() => { result.current.actions.revealResolvedSettle(token, 4) })
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledWith(903, 2, expect.objectContaining({ thread_id: 903 }))

    act(() => { result.current.actions.revealResolvedSettle(token, 4) })
    expect(enterRatingView).toHaveBeenCalledTimes(1)
  })
})
