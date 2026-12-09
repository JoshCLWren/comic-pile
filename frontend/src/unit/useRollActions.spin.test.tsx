/**
 * #6046 — Roll activation owns one authoritative command and one settle.
 *
 * These cases use fake timers and injected promises only: no real-time waits,
 * no random winner and no network. Repeated taps, a rejected offer, a refreshed
 * pool and a missing renderer must all leave the button usable.
 */
import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { KeyboardEvent } from 'react'
import type { NavigateFunction } from 'react-router-dom'
import {
  ROLL_SETTLE_TIMEOUT_MS,
  useRollActions,
} from '../pages/RollPage/useRollActions'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import {
  readRollPendingSelection,
  useRollPendingSelectionController,
  writeRollPendingSelection,
} from '../state/rollPendingSelection'
import type { DiceFaceArt } from '../components/diceTypes'
import type { RollResponse } from '../types'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import { cast } from '../utils/cast'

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
  options: { reducedMotion?: boolean; pendingThreadId?: number | null } = {},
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
      bootstrap: {
        session_id: 1,
        user_id: 1,
        pending_thread_id: null,
        last_rolled_result: null,
        session_mode: {
          active_bandwidth: 'balanced', predicted_bandwidth: 'balanced', bandwidth_confidence: 0.6,
          bandwidth_source: 'inferred', bandwidth_version: null, active_intent: 'momentum',
          predicted_intent: 'momentum', intent_confidence: 0.6, intent_source: 'inferred',
          intent_version: null, session_mode_correction_guidance: null,
        },
        active_thread: null,
        roll_pool: [],
        snoozed_threads: [],
        snoozed_count: 0,
      },
      rollPool: [],
      // SAFETY: routing is never invoked by the activation paths exercised here.
      navigate: vi.fn() as NavigateFunction,
      mutations: {
        setDieMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        rollMutation: { mutate: roll, isPending: false },
        snoozeMutation: {
          mutate: vi.fn(() => Promise.resolve({ response: undefined, refreshed: true, refreshError: null })),
          isPending: false,
        },
        moveToFrontMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        moveToBackMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        shuffleQueueMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        unsnoozeMutation: { mutate: vi.fn((_threadId: number) => Promise.resolve({ ...rollResponse(1, 1), restored: true })), isPending: false },
      },
      refetchBootstrap: vi.fn(() => Promise.resolve(undefined)),
      enterRatingView,
      getFaceArt: () => faceArt,
      getDieSides: () => 6,
      reducedMotion: options.reducedMotion ?? false,
    })
    return { state, actions }
  })
  return { result: result.result, roll, enterRatingView }
}

async function flushMicrotasks(): Promise<void> {
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
  })
}

describe('authoritative spin activation (#6046)', () => {
  beforeEach(() => { vi.useFakeTimers(); localStorage.clear() })
  afterEach(() => { vi.useRealTimers() })

  it('issues exactly one command for repeated taps and settles on the response identity', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(3, 2)))
    const { result } = renderActions(roll, enterRatingView)

    act(() => {
      result.current.actions.handleRoll()
      result.current.actions.handleRoll()
      result.current.actions.handleRoll()
    })
    expect(roll).toHaveBeenCalledTimes(1)
    expect(result.current.state.isRolling).toBe(true)

    await flushMicrotasks()
    expect(result.current.actions.spin?.face).toBe(4)
    expect(result.current.actions.spin?.issueId).toBe(103)
    expect(result.current.actions.spin?.threadId).toBe(903)
    // The successful offer seeds the browser pending selection (#6493).
    expect(readRollPendingSelection(1)).toMatchObject({ threadId: 903, issueId: 103 })

    act(() => { result.current.actions.handleSettled(result.current.actions.spin?.token ?? 0, 4) })
    expect(result.current.state.isRolling).toBe(false)
    expect(result.current.state.rolledResult).toBe(4)
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledWith(903, 2, expect.objectContaining({ thread_id: 903 }))
  })

  it('uses returned identity when a pool refresh changes the numeric face', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(5, 1)))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    expect(result.current.actions.spin?.face).toBe(6)
    act(() => { result.current.actions.handleSettled(result.current.actions.spin?.token ?? 0, 6) })
    expect(enterRatingView).toHaveBeenCalledWith(905, 1, expect.anything())
  })

  it('settles immediately for reduced motion and reports the winner once', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(1, 1)))
    const { result } = renderActions(roll, enterRatingView, { reducedMotion: true })

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(result.current.state.isRolling).toBe(false)
    expect(result.current.actions.spin?.face).toBe(2)

    act(() => { vi.advanceTimersByTime(ROLL_SETTLE_TIMEOUT_MS) })
    expect(enterRatingView).toHaveBeenCalledTimes(1)
  })

  it('falls back to a settle when the renderer never reports one', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(0, 1)))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    expect(enterRatingView).not.toHaveBeenCalled()
    act(() => { vi.advanceTimersByTime(ROLL_SETTLE_TIMEOUT_MS) })
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(result.current.state.isRolling).toBe(false)

    act(() => { result.current.actions.handleSettled(result.current.actions.spin?.token ?? 0, 1) })
    expect(enterRatingView).toHaveBeenCalledTimes(1)
  })

  it('restores usability after a rejection so the reader can retry', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>()
      .mockRejectedValueOnce(Object.assign(new Error('server down'), { response: { status: 500, data: { detail: 'server down' } } }))
      .mockResolvedValueOnce(rollResponse(2, 2))
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    expect(result.current.state.isRolling).toBe(false)
    expect(result.current.state.errorMessage).toContain('server down')
    expect(result.current.actions.spin).toBeNull()

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    expect(roll).toHaveBeenCalledTimes(2)
    expect(result.current.actions.spin?.face).toBe(3)
    errorSpy.mockRestore()
  })

  it('never issues a write for inspection or for an already pending offer', () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(1, 1)))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleThreadClick({ id: 901, title: 'Inspect' }) })
    expect(roll).not.toHaveBeenCalled()
    expect(result.current.state.isActionSheetOpen).toBe(true)

    const pending = renderActions(roll, enterRatingView, { pendingThreadId: 901 })
    act(() => { pending.result.current.actions.handleRoll() })
    expect(roll).not.toHaveBeenCalled()
    expect(enterRatingView).toHaveBeenCalledWith(
      901,
      null,
      expect.objectContaining({ id: 901, title: 'Fixture series' }),
    )
  })

  it('issues one command from keyboard activation and guards the default action', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(2, 2)))
    const { result } = renderActions(roll, enterRatingView)
    const preventDefault = vi.fn()
    const press = (key: string) => result.current.actions.handleKeyDown(
      cast<KeyboardEvent<HTMLDivElement>>({ key, preventDefault }),
    )

    act(() => {
      press('Enter')
      press(' ')
      press('Escape')
    })
    expect(roll).toHaveBeenCalledTimes(1)
    expect(preventDefault).toHaveBeenCalledTimes(2)
    await flushMicrotasks()
    expect(result.current.actions.spin?.face).toBe(3)
  })

  it('ignores a renderer settle reported for an obsolete token', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(2, 2)))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    const token = result.current.actions.spin?.token ?? 0

    act(() => { result.current.actions.handleSettled(token + 1, 3) })
    expect(enterRatingView).not.toHaveBeenCalled()
    expect(result.current.state.isRolling).toBe(true)

    act(() => { result.current.actions.handleSettled(token, 3) })
    expect(enterRatingView).toHaveBeenCalledTimes(1)
  })

  it('reports an unmappable response and leaves the button usable', async () => {
    // SAFETY: an out-of-range result whose identity is absent from the command-time
    // snapshot cannot be mapped to any face, so the hook must surface an error.
    const unmatched = rollResponse(50, 7)
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(unmatched))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    expect(result.current.state.errorMessage)
      .toBe('The roll result could not be matched to a die face. Please roll again.')
    expect(result.current.state.isRolling).toBe(false)
    expect(result.current.actions.spin).toBeNull()

    act(() => { result.current.actions.handleRoll() })
    expect(roll).toHaveBeenCalledTimes(2)
  })

  it('clears the settled spin when the rating view closes so the die resumes idle', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(3, 2)))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    const token = result.current.actions.spin?.token ?? 0
    act(() => { result.current.actions.handleSettled(token, 4) })
    expect(result.current.actions.spin).not.toBeNull()

    // Rate is open: the winner stays presented.
    act(() => { result.current.state.setIsRatingView(true) })
    expect(result.current.actions.spin?.face).toBe(4)

    // Cancel/save closes Rate: the old settle must not replay or freeze the die.
    act(() => { result.current.state.setIsRatingView(false) })
    expect(result.current.actions.spin).toBeNull()
  })

  it('cancels a pending settle when another thread is selected', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(2, 2)))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    const token = result.current.actions.spin?.token ?? 0
    expect(result.current.state.isRolling).toBe(true)

    act(() => { result.current.state.setSelectedThreadId(999) })
    expect(result.current.state.isRolling).toBe(false)
    act(() => { result.current.actions.handleSettled(token, 3) })
    expect(enterRatingView).not.toHaveBeenCalled()
  })
})
