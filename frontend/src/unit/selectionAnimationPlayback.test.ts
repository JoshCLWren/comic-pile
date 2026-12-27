import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('../pages/RollPage/useRollThreadActions', () => ({
  useRollThreadActions: () => ({
    handleThreadClick: vi.fn(),
    handleShufflePool: vi.fn(),
    performShuffle: vi.fn(),
    handleAction: vi.fn(),
    handleSetDie: vi.fn(),
  }),
}))

vi.mock('../pages/RollPage/rollOfferRecovery', () => ({
  recoverCommittedReroll: vi.fn(),
  recoverPendingRollOffer: vi.fn(),
}))

vi.mock('../pages/RollPage/useUnseenLanding', () => ({
  useUnseenLanding: () => {},
}))

import { useRollActions } from '../pages/RollPage/useRollActions'

function makeState(overrides: Record<string, unknown> = {}) {
  return {
    isRolling: false,
    rolledResult: null,
    selectedThreadId: null,
    isOverrideOpen: false,
    overrideThreadId: '',
    overrideErrorMessage: '',
    snoozedExpanded: false,
    isDieModalOpen: false,
    isSetCurrentIssueOpen: false,
    selectedThread: null,
    isActionSheetOpen: false,
    isDirectReadOpen: false,
    openLayers: [],
    activeRatingThread: null,
    showMigrationDialog: false,
    threadToMigrate: null,
    showSimpleMigration: false,
    isRatingView: false,
    isShuffleOpen: false,
    shuffleError: '',
    rating: null,
    errorMessage: '',
    suppressPendingAutoOpenRef: { current: false },
    rollIntervalRef: { current: null },
    rollTimeoutRef: { current: null },
    setIsRolling: vi.fn(),
    setRolledResult: vi.fn(),
    setSelectedThreadId: vi.fn(),
    setIsOverrideOpen: vi.fn(),
    setOverrideThreadId: vi.fn(),
    setOverrideErrorMessage: vi.fn(),
    setSnoozedExpanded: vi.fn(),
    setIsDieModalOpen: vi.fn(),
    setIsSetCurrentIssueOpen: vi.fn(),
    setSelectedThread: vi.fn(),
    setIsActionSheetOpen: vi.fn(),
    setIsDirectReadOpen: vi.fn(),
    openLayer: vi.fn(),
    closeLayer: vi.fn(),
    setActiveRatingThread: vi.fn(),
    setShowMigrationDialog: vi.fn(),
    setThreadToMigrate: vi.fn(),
    setShowSimpleMigration: vi.fn(),
    setIsRatingView: vi.fn(),
    setIsShuffleOpen: vi.fn(),
    setShuffleError: vi.fn(),
    setRating: vi.fn(),
    setErrorMessage: vi.fn(),
    ...overrides,
  } as any
}

describe('useRollActions selection animation playback', () => {
  beforeEach(() => {
    vi.useFakeTimers()
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
  })

  it('plays a pre-decided non-die result without waiting for a die settle', async () => {
    const response = { thread_id: 42, issue_id: 99, result: 3, die_size: 6 } as any
    const rollMutation = { mutate: vi.fn().mockResolvedValue(response), refreshPoolAfterResult: vi.fn() }
    const enterRatingView = vi.fn().mockResolvedValue(undefined)
    const pendingSelection = { read: () => null, selection: null, seedFromOffer: vi.fn() }
    const state = makeState()

    const { result } = renderHook(() =>
      useRollActions({
        state,
        pendingSelection: pendingSelection as any,
        navigate: vi.fn() as any,
        mutations: { rollMutation, rerollMutation: { mutate: vi.fn() } } as any,
        refetchRollPool: vi.fn().mockResolvedValue(undefined),
        enterRatingView,
        getFaceArt: () => null,
        getDieSides: () => 6,
        getPoolSize: () => 7, // non-die pool size
        getSelectionAnimationPreference: () => 'auto',
        getSelectionAnimationUnlock: () => null,
        reducedMotion: false,
      }),
    )

    await act(async () => {
      result.current.handleRoll()
      await Promise.resolve()
    })

    // Result was decided by the server response before playback reveal.
    expect(rollMutation.mutate).toHaveBeenCalledTimes(1)
    expect(pendingSelection.seedFromOffer).toHaveBeenCalledWith(response)
    expect(result.current.selectionAnimation).toEqual({ id: 'wheel', reason: 'rotation' })
    // No die spin is commanded for the non-die placeholder playback.
    expect(result.current.spin).toBeNull()
    // Playback has not revealed yet (timer-driven placeholder).
    expect(enterRatingView).not.toHaveBeenCalled()

    await act(async () => {
      vi.advanceTimersByTime(900)
    })

    expect(enterRatingView).toHaveBeenCalledWith(42, 3, response)
  })

  it('keeps the existing die path for supported die-matching pool sizes', async () => {
    const response = { thread_id: 7, issue_id: 11, result: 2, die_size: 6 } as any
    const rollMutation = { mutate: vi.fn().mockResolvedValue(response), refreshPoolAfterResult: vi.fn() }
    const enterRatingView = vi.fn().mockResolvedValue(undefined)
    const pendingSelection = { read: () => null, selection: null, seedFromOffer: vi.fn() }
    const state = makeState()

    const { result } = renderHook(() =>
      useRollActions({
        state,
        pendingSelection: pendingSelection as any,
        navigate: vi.fn() as any,
        mutations: { rollMutation, rerollMutation: { mutate: vi.fn() } } as any,
        refetchRollPool: vi.fn().mockResolvedValue(undefined),
        enterRatingView,
        getFaceArt: () => [
          { face: 1, issueId: 10, threadId: 6 },
          { face: 2, issueId: 11, threadId: 7 },
          { face: 3, issueId: 12, threadId: 8 },
          { face: 4, issueId: 13, threadId: 9 },
          { face: 5, issueId: 14, threadId: 10 },
          { face: 6, issueId: 15, threadId: 11 },
        ] as any,
        getDieSides: () => 6,
        getPoolSize: () => 6, // die-matching pool
        getSelectionAnimationPreference: () => 'auto',
        getSelectionAnimationUnlock: () => null,
        reducedMotion: false,
      }),
    )

    await act(async () => {
      result.current.handleRoll()
      await Promise.resolve()
    })

    expect(result.current.selectionAnimation).toEqual({ id: 'die', reason: 'die-matching-pool' })
    // Die path commands a spin and waits for renderer settle; it does NOT auto-reveal.
    expect(result.current.spin).not.toBeNull()
    expect(enterRatingView).not.toHaveBeenCalled()
  })
})
