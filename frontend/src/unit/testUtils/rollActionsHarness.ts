/**
 * Shared hook harness for the `useRollActions` unit suites.
 *
 * Fake timers and injected promises only: no real-time waits, no random winner
 * and no network.
 */
import { act, renderHook } from '../../test/renderWithQueryClient'
import { vi } from 'vitest'
import type { NavigateFunction } from 'react-router-dom'
import { useRollActions } from '../../pages/RollPage/useRollActions'
import { useRollPageState } from '../../pages/RollPage/useRollPageState'
import {
  useRollPendingSelectionController,
  writeRollPendingSelection,
} from '../../state/rollPendingSelection'
import type { DiceFaceArt } from '../../components/diceTypes'
import type { RollResponse } from '../../types'

export const faceArt: DiceFaceArt[] = Array.from({ length: 6 }, (_, index) => ({
  face: index + 1,
  issueId: index === 0 ? 0 : 100 + index,
  threadId: 900 + index,
  coverUrl: null,
  identityLabel: `Fixture ${index + 1}`,
}))

export function rollResponse(threadOffset: number, result: number): RollResponse {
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

export interface Harness {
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

export type RollMock = ReturnType<typeof vi.fn<() => Promise<RollResponse>>>
export type EnterRatingMock = ReturnType<typeof vi.fn<() => Promise<void>>>

export function renderActions(
  roll: RollMock,
  enterRatingView: EnterRatingMock,
  options: {
    reducedMotion?: boolean
    pendingThreadId?: number | null
    faces?: DiceFaceArt[]
    poolSize?: number
    selectionAnimationPreference?: 'auto' | 'die' | 'wheel' | 'longbox' | 'deck' | 'grid'
    selectionAnimationUnlock?: { completedRollCount: number; completedReads: number; distinctSeriesRead: number } | null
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
      getFaceArt: () => options.faces ?? faceArt,
      getDieSides: () => 6,
      getPoolSize: () => options.poolSize ?? 6,
      getSelectionAnimationPreference: () => options.selectionAnimationPreference ?? 'auto',
      getSelectionAnimationUnlock: () => options.selectionAnimationUnlock ?? null,
      reducedMotion: options.reducedMotion ?? false,
    })
    return { state, actions }
  })
  return { result: result.result, roll, enterRatingView, unmount: result.unmount }
}

export async function flushMicrotasks(): Promise<void> {
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
  })
}
