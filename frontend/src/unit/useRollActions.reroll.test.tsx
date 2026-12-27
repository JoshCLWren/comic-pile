/**
 * #7387 — Roll Again must land on the die the server actually committed.
 *
 * The offer steps the die up the ladder and replaces the pool, so a winner on
 * a newly exposed face cannot be resolved against the pre-command mapping.
 * These cases freeze the die plan at command time and advance it inside the
 * reroll response, exactly as a committed write does on the live page.
 */
import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { NavigateFunction } from 'react-router-dom'
import { ROLL_ACTION_ANNOUNCE_MS, useRollActions } from '../pages/RollPage/useRollActions'
import { useRollPageState } from '../pages/RollPage/useRollPageState'
import { useRollPendingSelectionController } from '../state/rollPendingSelection'
import type { DiceFaceArt } from '../components/diceTypes'
import type { RollResponse } from '../types'

const initialFaces: DiceFaceArt[] = Array.from({ length: 6 }, (_, index) => ({
  face: index + 1,
  issueId: index === 0 ? 0 : 100 + index,
  threadId: 900 + index,
  coverUrl: null,
  identityLabel: `Fixture ${index + 1}`,
}))

function offer(threadOffset: number, result: number): RollResponse {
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

interface RerollHarness {
  unmount: () => void
  result: {
    current: {
      state: ReturnType<typeof useRollPageState>
      actions: ReturnType<typeof useRollActions>
    }
  }
  roll: ReturnType<typeof vi.fn<() => Promise<RollResponse>>>
  enterRatingView: ReturnType<typeof vi.fn<() => Promise<void>>>
}

function renderReroll(
  reroll: (passedThreadId?: number) => Promise<RollResponse>,
  getters: { faces?: () => readonly DiceFaceArt[] | null; sides?: () => number; onSnoozed?: (id: number, label: string) => void } = {},
): RerollHarness {
  const enterRatingView = vi.fn<() => Promise<void>>(() => Promise.resolve())
  const roll = vi.fn<() => Promise<RollResponse>>(() => Promise.resolve(offer(0, 1)))
  const rendered = renderHook(() => {
    const state = useRollPageState()
    const pendingSelection = useRollPendingSelectionController(1)
    const actions = useRollActions({
      state,
      pendingSelection,
      // SAFETY: test double stands in for NavigateFunction in this hook harness.
      navigate: vi.fn() as NavigateFunction,
      mutations: {
        setDieMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        rollMutation: { mutate: roll, isPending: false },
        rerollMutation: { mutate: reroll, isPending: false },
        snoozeMutation: {
          mutate: vi.fn(() => Promise.resolve({ response: undefined, refreshed: true, refreshError: null })),
          isPending: false,
        },
        moveToFrontMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        moveToBackMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        shuffleQueueMutation: { mutate: vi.fn(() => Promise.resolve()), isPending: false },
        unsnoozeMutation: {
          mutate: vi.fn(() => Promise.resolve({ ...offer(1, 1), restored: true })),
          isPending: false,
        },
      },
      refetchRollPool: vi.fn(() => Promise.resolve()),
      enterRatingView,
      onSeriesSnoozed: getters.onSnoozed,
      getFaceArt: getters.faces ?? (() => initialFaces),
      getDieSides: getters.sides ?? (() => 6),
    })
    return { state, actions }
  })
  return { ...rendered, roll, enterRatingView }
}

async function flushMicrotasks(): Promise<void> {
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
  })
}

/** Roll once, settle, then open Rate so a Roll Again can be commanded. */
async function enterRating(harness: RerollHarness): Promise<void> {
  act(() => { harness.result.current.actions.handleRoll() })
  await flushMicrotasks()
  act(() => {
    harness.result.current.actions.handleSettled(harness.result.current.actions.spin?.token ?? 0, 1)
    harness.result.current.state.setIsRatingView(true)
  })
  harness.enterRatingView.mockClear()
}

describe('committed Roll Again landing (#7387)', () => {
  beforeEach(() => { vi.useFakeTimers(); localStorage.clear() })
  afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks() })

  it('uses the passed comic identity and never keeps its stale cover on the replacement die', async () => {
    const onSnoozed = vi.fn()
    const staleFaces = initialFaces.map(face => face.threadId === 900
      ? { ...face, coverUrl: '/passed.jpg', identityLabel: 'Paper Girls #1' }
      : face)
    const harness = renderReroll(() => Promise.resolve({ ...offer(1, 2), snoozed_thread_id: 900 }), {
      faces: () => staleFaces, onSnoozed,
    })
    await enterRating(harness)
    await act(async () => harness.result.current.actions.handleReroll(900))
    const presentation = harness.result.current.actions.rerollPresentation
    expect(presentation).not.toBeNull()
    expect(presentation?.faceArt?.some(face => face.coverUrl === '/passed.jpg')).toBe(false)
    expect(presentation?.faceArt?.find(face => face.threadId === 901)?.face).toBe(2)
    act(() => harness.result.current.actions.handleSettled(harness.result.current.actions.spin?.token ?? 0, 2))
    expect(onSnoozed).toHaveBeenCalledExactlyOnceWith(900, 'Paper Girls #1')
  })

  it('commands the landed faces and committed d8 when the winner is newly exposed', async () => {
    // The pre-command d6 has no face for thread 907; matching that identity
    // against the old snapshot would skip the die motion entirely.
    const committedFaces: DiceFaceArt[] = Array.from({ length: 8 }, (_, index) => ({
      face: index + 1,
      issueId: 100 + index + 1,
      threadId: 900 + index + 1,
      coverUrl: null,
      identityLabel: `Fixture ${index + 2}`,
    }))
    let currentFaces: readonly DiceFaceArt[] = initialFaces
    let currentSides = 6
    const reroll = vi.fn(() => {
      // The committed write steps the die and exposes new faces before its
      // response arrives; the getters must now read that refreshed plan.
      currentFaces = committedFaces
      currentSides = 8
      return Promise.resolve({
        ...offer(7, 7),
        die_size: 8,
        face_landings: [2, 5, 7],
        resolving_face: 7,
      })
    })
    const harness = renderReroll(reroll, {
      faces: () => currentFaces,
      sides: () => currentSides,
    })
    await enterRating(harness)

    act(() => { void harness.result.current.actions.handleReroll() })
    expect(reroll).toHaveBeenCalledWith(900)
    // Roll Again keeps the current Rate workspace mounted while the committed
    // die animates over it; the comic should not disappear into a reflowed Roll
    // stage between the two rating sessions (#7435).
    expect(harness.result.current.state.isRatingView).toBe(true)
    await flushMicrotasks()

    expect(harness.result.current.actions.rerollPresentation?.sides).toBe(8)
    expect(harness.result.current.actions.spin).toMatchObject({ face: 2, issueId: 102, threadId: 902 })
    expect(harness.enterRatingView).not.toHaveBeenCalled()

    for (let index = 0; index < 3; index += 1) {
      const token = harness.result.current.actions.spin?.token ?? 0
      const face = harness.result.current.actions.spin?.face ?? 0
      act(() => { harness.result.current.actions.handleSettled(token, face) })
      if (index < 2) act(() => { vi.advanceTimersByTime(ROLL_ACTION_ANNOUNCE_MS) })
    }
    expect(harness.result.current.actions.spin).toMatchObject({ face: 7, issueId: 107, threadId: 907 })
    expect(harness.enterRatingView).toHaveBeenCalledTimes(1)
    expect(harness.enterRatingView).toHaveBeenCalledWith(907, 7, expect.objectContaining({ thread_id: 907 }))
  })

  it('animates a committed reroll even when the refreshed plan cannot name the winner', async () => {
    // A partially refreshed card batch leaves the newly exposed face blank, so
    // no face matches the winner's identity. The die must still tumble to the
    // committed face; the winner itself stays the authoritative response.
    const reroll = vi.fn(() => Promise.resolve({
      ...offer(7, 7),
      die_size: 8,
      face_landings: [3, 7],
      resolving_face: 7,
    }))
    const harness = renderReroll(reroll, { sides: () => 8 })
    await enterRating(harness)

    act(() => { void harness.result.current.actions.handleReroll() })
    await flushMicrotasks()
    expect(harness.result.current.actions.rerollPresentation?.sides).toBe(8)
    // One bounded settle on the committed d8 instead of skipping to Rate.
    expect(harness.result.current.actions.spin).toMatchObject({ face: 7, threadId: 907 })
    expect(harness.enterRatingView).not.toHaveBeenCalled()

    const token = harness.result.current.actions.spin?.token ?? 0
    act(() => { harness.result.current.actions.handleSettled(token, 7) })
    expect(harness.enterRatingView).toHaveBeenCalledWith(907, 7, expect.objectContaining({ thread_id: 907 }))
  })

  it('shows the server-saved comic when a stale die face belongs to another comic (#8106)', async () => {
    const staleFaces = initialFaces.map(face => face.face === 2
      ? { ...face, issueId: 205, threadId: 905, coverUrl: '/swamp-thing.jpg', identityLabel: 'Swamp Thing (1985) #5' }
      : face)
    const saved = {
      ...offer(7, 2),
      title: 'Greyshirt: Indigo Sunset',
      issue_number: '1',
      face_landings: [2],
      resolving_face: 2,
      direct_face: 2,
      result_view: {
        series_title: 'Greyshirt: Indigo Sunset',
        issue_number: '1',
        story_title: null,
        cover_url: '/greyshirt.jpg',
        cover_date: null,
        credits: [],
        tags: { characters: [], teams: [], other: [] },
        reason: null,
      },
    }
    const harness = renderReroll(() => Promise.resolve(saved), { faces: () => staleFaces })
    await enterRating(harness)

    act(() => { void harness.result.current.actions.handleReroll(900) })
    await flushMicrotasks()

    const resolvingFace = harness.result.current.actions.rerollPresentation?.faceArt
      ?.find(face => face.face === 2)
    expect(resolvingFace).toMatchObject({
      face: 2,
      issueId: 107,
      threadId: 907,
      coverUrl: '/greyshirt.jpg',
      identityLabel: 'Greyshirt: Indigo Sunset #1',
      action: null,
    })
    expect(harness.result.current.actions.spin).toMatchObject({
      face: 2,
      issueId: 107,
      threadId: 907,
      identityLabel: 'Greyshirt: Indigo Sunset #1',
    })
    // No other stale face cover is presented as the rolled comic.
    expect(harness.result.current.actions.rerollPresentation?.faceArt
      ?.some(face => face.coverUrl === '/swamp-thing.jpg')).toBe(false)
  })

  it('restores the pending rating view after a definite reroll failure', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    const reroll = vi.fn(() => Promise.reject(
      Object.assign(new Error('server down'), { response: { status: 500, data: { detail: 'server down' } } }),
    ))
    const harness = renderReroll(reroll)
    await enterRating(harness)

    act(() => { void harness.result.current.actions.handleReroll() })
    await flushMicrotasks()
    expect(harness.result.current.state.errorMessage).toContain('server down')
    expect(harness.result.current.actions.rerollPresentation).toBeNull()
    expect(harness.result.current.state.isRolling).toBe(false)
    // The passed series was never committed: its rating view is restored in
    // place, so the reader can retry Roll Again or submit the rating.
    expect(harness.enterRatingView).toHaveBeenCalledTimes(1)
    expect(harness.enterRatingView).toHaveBeenCalledWith(900, 1, expect.objectContaining({ id: 900 }))
    // A die tap reopens that pending offer instead of issuing a fresh roll.
    act(() => { harness.result.current.actions.handleRoll() })
    expect(harness.roll).toHaveBeenCalledTimes(1)
    expect(harness.enterRatingView).toHaveBeenCalledTimes(2)
    errorSpy.mockRestore()
  })
})
