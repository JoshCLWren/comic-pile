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
  ROLL_ACTION_ANNOUNCE_MS,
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
  options: {
    reducedMotion?: boolean
    pendingThreadId?: number | null
    faces?: DiceFaceArt[]
    /** Dynamic getters simulate a committed roll refreshing the die plan. */
    getFaceArt?: () => readonly DiceFaceArt[] | null
    getDieSides?: () => number
  } = {},
  reroll?: (passedThreadId?: number) => Promise<RollResponse>,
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
        rerollMutation: { mutate: reroll ?? vi.fn(), isPending: false },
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
      getFaceArt: options.getFaceArt ?? (() => options.faces ?? faceArt),
      getDieSides: options.getDieSides ?? (() => 6),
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

  it('leaves Rate for one reroll spin and opens only the settled replacement', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(0, 1)))
    const reroll = vi.fn(() => Promise.resolve(rollResponse(2, 3)))
    const { result } = renderActions(roll, enterRatingView, {}, reroll)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    act(() => {
      result.current.actions.handleSettled(result.current.actions.spin?.token ?? 0, 1)
      result.current.state.setIsRatingView(true)
    })
    enterRatingView.mockClear()

    act(() => {
      void result.current.actions.handleReroll()
      void result.current.actions.handleReroll()
    })
    expect(reroll.mock.calls).toEqual([[900]])
    expect(result.current.state.isRatingView).toBe(false)
    await flushMicrotasks()
    expect(result.current.actions.spin).toMatchObject({ face: 3, threadId: 902, issueId: 102 })
    expect(enterRatingView).not.toHaveBeenCalled()

    act(() => { result.current.actions.handleSettled(result.current.actions.spin?.token ?? 0, 3) })
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledWith(902, 3, expect.objectContaining({ thread_id: 902 }))
  })

  it('rebuilds the Roll Again landing on the committed die when the winner is a newly exposed face (#7387)', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(0, 1)))
    // The pre-command d6 has no face for thread 907. Matching that identity
    // against the old snapshot would return null and skip the die motion.
    const committedFaces: DiceFaceArt[] = Array.from({ length: 8 }, (_, index) => ({
      face: index + 1,
      issueId: 100 + index + 1,
      threadId: 900 + index + 1,
      coverUrl: null,
      identityLabel: `Fixture ${index + 2}`,
    }))
    let currentFaces: readonly DiceFaceArt[] = faceArt
    let currentSides = 6
    const rerollResponse: RollResponse = {
      ...rollResponse(7, 7),
      die_size: 8,
      face_landings: [2, 5, 7],
      resolving_face: 7,
    }
    const reroll = vi.fn(() => {
      // The committed write steps the die and exposes new faces before its
      // response arrives; the getters must now read that refreshed plan.
      currentFaces = committedFaces
      currentSides = 8
      return Promise.resolve(rerollResponse)
    })
    const { result } = renderActions(
      roll,
      enterRatingView,
      { getFaceArt: () => currentFaces, getDieSides: () => currentSides },
      reroll,
    )

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    act(() => {
      result.current.actions.handleSettled(result.current.actions.spin?.token ?? 0, 1)
      result.current.state.setIsRatingView(true)
    })
    enterRatingView.mockClear()

    act(() => { void result.current.actions.handleReroll() })
    expect(reroll).toHaveBeenCalledWith(900)
    expect(result.current.state.isRatingView).toBe(false)
    await flushMicrotasks()

    // The landing is commanded against the committed d8 plan, not the old d6.
    expect(result.current.actions.rerollPresentation?.sides).toBe(8)
    expect(result.current.actions.spin).toMatchObject({ face: 2, issueId: 102, threadId: 902 })
    expect(enterRatingView).not.toHaveBeenCalled()

    for (let index = 0; index < 3; index += 1) {
      const token = result.current.actions.spin?.token ?? 0
      const face = result.current.actions.spin?.face ?? 0
      act(() => { result.current.actions.handleSettled(token, face) })
      if (index < 2) act(() => { vi.advanceTimersByTime(ROLL_ACTION_ANNOUNCE_MS) })
    }
    expect(result.current.actions.spin).toMatchObject({ face: 7, issueId: 107, threadId: 907 })
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledWith(907, 7, expect.objectContaining({ thread_id: 907 }))
  })

  it('restores the pending rating view after a definite reroll failure (#7387)', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(0, 1)))
    const reroll = vi.fn(() => Promise.reject(
      Object.assign(new Error('server down'), { response: { status: 500, data: { detail: 'server down' } } }),
    ))
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    const { result } = renderActions(roll, enterRatingView, {}, reroll)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    act(() => {
      result.current.actions.handleSettled(result.current.actions.spin?.token ?? 0, 1)
      result.current.state.setIsRatingView(true)
    })
    enterRatingView.mockClear()

    act(() => { void result.current.actions.handleReroll() })
    await flushMicrotasks()
    expect(result.current.state.errorMessage).toContain('server down')
    expect(result.current.actions.rerollPresentation).toBeNull()
    expect(result.current.state.isRolling).toBe(false)
    // The passed series was never committed, so its rating view is restored
    // without a remount: the reader can retry Roll Again or submit a rating.
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledWith(900, 1, expect.objectContaining({ id: 900 }))
    // A die tap reopens that pending offer instead of issuing a fresh roll.
    act(() => { result.current.actions.handleRoll() })
    expect(roll).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledTimes(2)
    errorSpy.mockRestore()
  })

  it('keeps one launch context through the draw and clears it when the offer ends', async () => {
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(rollResponse(3, 2)))
    const { result } = renderActions(roll, enterRatingView)
    const launch = { x: 0.25, y: -0.5, seed: 0x1234 }

    act(() => { result.current.actions.handleRoll(launch) })
    expect(result.current.actions.launch).toEqual(launch)
    await flushMicrotasks()
    expect(result.current.actions.spin?.launch).toEqual(launch)
    expect(roll).toHaveBeenCalledTimes(1)

    const token = result.current.actions.spin?.token ?? 0
    act(() => { result.current.actions.handleSettled(token, 4) })
    expect(result.current.actions.launch).toEqual(launch)
    act(() => { result.current.state.setIsRatingView(true) })
    act(() => { result.current.state.setIsRatingView(false) })
    expect(result.current.actions.launch).toBeNull()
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
    expect(result.current.actions.spin?.launch).toMatchObject({ x: 0, y: 0 })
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

  it('never settles or rates a numeric face when the landed identity matches no face', async () => {
    // Thread/issue 999 do not exist on this die, but result 2 is a real face:
    // the numeric position must not stand in for the unmatched identity.
    const unmatchedIdentity = { ...rollResponse(1, 2), thread_id: 999, issue_id: 999 }
    const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
    const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(unmatchedIdentity))
    const { result } = renderActions(roll, enterRatingView)

    act(() => { result.current.actions.handleRoll() })
    await flushMicrotasks()
    expect(result.current.state.errorMessage)
      .toBe('The roll result could not be matched to a die face. Please roll again.')
    expect(result.current.actions.spin).toBeNull()
    expect(result.current.state.isRolling).toBe(false)
    act(() => { vi.runOnlyPendingTimers() })
    expect(enterRatingView).not.toHaveBeenCalled()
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

  function actionSequence(reducedMotion = false) {
    const response = {
      ...rollResponse(1, 2),
      face_landings: [5, 5, 2],
      resolving_face: 2,
      direct_face: 2,
    }
    const faces: DiceFaceArt[] = [
      ...faceArt.slice(0, 4),
      ...[5, 6].map((face): DiceFaceArt => ({
        face, action: { kind: 'roll-again' }, threadId: null, issueId: null, coverUrl: null,
      })),
    ]
    const roll = vi.fn<() => Promise<RollResponse>>().mockResolvedValue(response)
    const enterRatingView = vi.fn<() => Promise<void>>().mockResolvedValue(undefined)
    const harness = renderActions(roll, enterRatingView, { reducedMotion, faces })
    act(() => { harness.result.current.actions.handleRoll() })
    return harness
  }

  it('holds each repeated action once, ignores duplicate settle events and reveals exactly the final comic', async () => {
    const { result, roll, enterRatingView } = actionSequence()
    await flushMicrotasks()
    const first = result.current.actions.spin?.token ?? 0
    const firstLaunch = result.current.actions.spin?.launch
    expect(firstLaunch).toMatchObject({ x: 0, y: 0 })
    for (const token of [first, first + 1]) {
      expect(result.current.actions.spin).toMatchObject({ token, face: 5, launch: firstLaunch })
      expect(result.current.actions.isResolvingSettle(token)).toBe(false)
      act(() => { result.current.actions.handleSettled(token, 5) })
      expect(result.current.actions.landingAnnouncement).toMatchObject({ face: 5, label: 'Roll Again' })
      act(() => { vi.advanceTimersByTime(ROLL_ACTION_ANNOUNCE_MS - 1) })
      act(() => {
        result.current.actions.handleRoll()
        result.current.actions.handleSettled(token, 5)
      })
      expect(result.current.actions.spin?.token).toBe(token)
      expect(result.current.state.isRolling).toBe(true)
      expect(enterRatingView).not.toHaveBeenCalled()
      act(() => { vi.advanceTimersByTime(1) })
    }
    const final = first + 2
    expect(result.current.actions.spin).toMatchObject({ token: final, face: 2, issueId: 101, threadId: 901, launch: firstLaunch })
    expect(result.current.actions.isResolvingSettle(final)).toBe(true)
    expect(enterRatingView).not.toHaveBeenCalled()
    act(() => {
      result.current.actions.handleSettled(first, 5)
      result.current.actions.handleSettled(final, 2)
      result.current.actions.handleSettled(final, 2)
      vi.runOnlyPendingTimers()
    })
    expect(roll).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledWith(901, 2, expect.objectContaining({ issue_id: 101 }))
    expect(result.current.actions.landingAnnouncement).toBeNull()
  })

  it('uses the timeout for each missing renderer callback without prematurely rating', async () => {
    const { result, roll, enterRatingView } = actionSequence()
    await flushMicrotasks()
    for (let step = 0; step < 2; step++) {
      act(() => { vi.advanceTimersByTime(ROLL_SETTLE_TIMEOUT_MS) })
      expect(result.current.actions.landingAnnouncement?.label).toBe('Roll Again')
      expect(enterRatingView).not.toHaveBeenCalled()
      act(() => { vi.advanceTimersByTime(ROLL_ACTION_ANNOUNCE_MS) })
    }
    expect(result.current.actions.spin?.face).toBe(2)
    expect(enterRatingView).not.toHaveBeenCalled()
    act(() => { vi.advanceTimersByTime(ROLL_SETTLE_TIMEOUT_MS) })
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(roll).toHaveBeenCalledTimes(1)
  })

  it('skips decorative action waits under reduced motion and settles only once', async () => {
    const { result, roll, enterRatingView } = actionSequence(true)
    await flushMicrotasks()
    expect(result.current.actions.spin).toMatchObject({ face: 2, issueId: 101 })
    expect(result.current.actions.landingAnnouncement).toBeNull()
    expect(result.current.state.isRolling).toBe(false)
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    act(() => { vi.runOnlyPendingTimers() })
    expect(roll).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledTimes(1)
  })

  it('recovers the final issue on remount during an action without replaying the offer', async () => {
    const { result, roll, enterRatingView, unmount } = actionSequence()
    await flushMicrotasks()
    act(() => { result.current.actions.handleSettled(result.current.actions.spin?.token ?? 0, 5) })
    expect(readRollPendingSelection(1)).toMatchObject({ threadId: 901, issueId: 101 })
    unmount()
    const restored = renderActions(roll, enterRatingView)
    act(() => {
      restored.result.current.actions.handleRoll()
      vi.runOnlyPendingTimers()
    })
    expect(roll).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledTimes(1)
    expect(enterRatingView).toHaveBeenCalledWith(901, 2, expect.objectContaining({ id: 901 }))
  })
})
