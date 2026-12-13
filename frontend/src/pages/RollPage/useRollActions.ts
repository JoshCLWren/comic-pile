import { useEffect, useRef, useState } from 'react'
import type { KeyboardEvent } from 'react'
import type { NavigateFunction } from 'react-router-dom'
import { queryClient } from '../../query/queryClient'
import { queryKeys } from '../../query/queryKeys'
import {
  canSnoozeSeries,
  SNOOZE_REQUIRES_PENDING_SERIES_REASON,
} from '../../components/snoozeAvailability'
import { getApiErrorDetail, getApiErrorStatus } from '../../utils/apiError'
import type { RollPoolThread } from '../../types/roll'
import type { RollResponse } from '../../types'
import type { RollUnsnoozeResponse } from '../../services/apiTypes'
import type { SnoozeMutationOutcome } from '../../hooks/useSnooze'
import { isAmbiguousNetworkFailure } from '../../hooks/ambiguousNetworkFailure'
import { seedRollPendingSelectionFromLastRoll } from '../../hooks/rollMutationReconciliation'
import { readRollSnoozes } from '../../services/api-roll'
import type { RollPendingSelectionController } from '../../state/rollPendingSelection'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import { ratingThreadFromPendingSelection } from './useRollPendingSession'
import type { ThreadMetadata } from './types'
import type { DiceFaceArt, DiceSpinCommand } from '../../components/diceTypes'
import {
  diceSpecialFaceLabel,
  diceSpecialFaceTargetLabel,
  type DiceSpecialFaceKind,
} from '../../components/diceSpecialFaces'
import {
  getRollSettleIdentity,
  resolveRollLandingSequence,
  snapshotRollFaces,
  type RollFaceSnapshot,
  type RollLandingStep,
} from './rollSpin'

/** Deterministic upper bound so an unavailable renderer can never spin forever. */
export const ROLL_SETTLE_TIMEOUT_MS = 1600
/** Brief lower-third pause on an action landing before the next commanded face. */
export const ROLL_ACTION_ANNOUNCE_MS = 800

/** The lower-third announcement for one intermediate action landing (#6793). */
export interface RollLandingAnnouncement {
  face: number
  kind: DiceSpecialFaceKind
  label: string
  detail: string | null
}

interface RollMutations {
  setDieMutation: { mutate: (die: number) => Promise<void>; isPending: boolean }
  rollMutation: { mutate: () => Promise<RollResponse>; isPending: boolean }
  snoozeMutation: {
    mutate: (expectedPendingThreadId?: number) => Promise<SnoozeMutationOutcome>
    isPending: boolean
    retryRefresh?: () => Promise<boolean>
  }
  moveToFrontMutation: { mutate: (id: number) => Promise<void>; isPending: boolean }
  moveToBackMutation: { mutate: (id: number) => Promise<void>; isPending: boolean }
  shuffleQueueMutation: { mutate: () => Promise<void>; isPending: boolean }
  unsnoozeMutation: { mutate: (threadId: number) => Promise<RollUnsnoozeResponse>; isPending: boolean }
}

interface UseRollActionsParams {
  state: RollPageState & RollPageStateSetters
  /**
   * Browser-owned pending selection (#6493). The die tap reopens it instead
   * of rolling again, the snooze guard reads its thread, and a successful
   * offer seeds it.
   */
  pendingSelection?: RollPendingSelectionController | null
  navigate: NavigateFunction
  mutations: RollMutations
  refetchRollPool: () => Promise<void>
  enterRatingView: (
    threadId: number | null,
    result?: number | null,
    metadata?: ThreadMetadata | null,
  ) => Promise<void>
  /**
   * Reports that the committed snooze could not refresh authoritative Roll
   * state. The action sheet has already closed by then, so the page owns the
   * visible recovery surface (a toast with a refresh-only retry).
   */
  onSnoozeRefreshFailed?: (refreshError: unknown) => void
  /** Read the exact displayed mapping at command time (never re-read later). */
  getFaceArt?: () => readonly DiceFaceArt[] | null
  getDieSides?: () => number
  reducedMotion?: boolean
}

/**
 * Owns the retained roll orchestration and thread actions: the timed dice
 * roll, the thread action sheet, die controls, and the pending-conflict
 * recovery path. Mutations are passed in from the page so this module never
 * creates a second server-state layer.
 */
/**
 * True when the mutation-owned scoped-resource refresh settled into an error.
 * Reading the already-run refresh's state costs no network request, so the
 * single-refresh contract keeps its feedback: a committed move/shuffle whose
 * pool refresh failed is reported the same way the snooze hook reports an
 * exhausted refresh (#4276), instead of a duplicate refetch whose rejection
 * used to surface through the action catch.
 */
function poolRefreshSettledErrored(): boolean {
  return [
    queryKeys.roll.eligibleIssueIdsAll(),
    queryKeys.roll.issueCardsAll(),
    queryKeys.roll.dieState(),
  ].some((queryKey) =>
    queryClient
      .getQueryCache()
      .findAll({ queryKey })
      .some((query) => query.state.error != null),
  )
}

const POOL_REFRESH_FAILED_REASON = 'the Roll pool did not refresh. Refresh the page to see the new order.'

export function useRollActions({
  state,
  pendingSelection,
  navigate,
  mutations,
  refetchRollPool,
  enterRatingView,
  onSnoozeRefreshFailed,
  getFaceArt = () => null,
  getDieSides = () => 6,
  reducedMotion = false,
}: UseRollActionsParams) {
  const {
    isRolling,
    rollIntervalRef,
    rollTimeoutRef,
    suppressPendingAutoOpenRef,
    selectedThread,
    selectedThreadId,
    setSelectedThread,
    setIsActionSheetOpen,
    setIsSetCurrentIssueOpen,
    setIsShuffleOpen,
    setShuffleError,
    setErrorMessage,
    setIsRolling,
    setRolledResult,
    isRatingView,
  } = state
  const {
    setDieMutation,
    rollMutation,
    snoozeMutation,
    moveToFrontMutation,
    moveToBackMutation,
    shuffleQueueMutation,
    unsnoozeMutation,
  } = mutations

  function handleThreadClick(thread: RollPoolThread) {
    setSelectedThread(thread)
    setIsActionSheetOpen(true)
  }

  /**
   * Opens the whole-queue shuffle confirmation instead of shuffling. The
   * mutation only runs from `performShuffle`, so one click can never reorder the
   * reader's entire queue on its own (issue #3261).
   */
  function handleShufflePool() {
    setShuffleError('')
    setIsShuffleOpen(true)
  }

  async function handleAction(action: string, inspectedIssueId?: number) {
    setIsActionSheetOpen(false)
    const isSnoozed = readRollSnoozes().includes(selectedThread!.id)

    try {
      switch (action) {
        case 'read': {
          // Explicit Read Now never enters the automatic Roll offer lifecycle.
          // Resolve the exact owned issue in the shared card and write only on Save.
          // When inspection resolved an exact issue id, carry it into the reader so
          // the handoff cannot drift to a different next-unread issue.
          if (inspectedIssueId != null && selectedThread != null) {
            setSelectedThread({ ...selectedThread, issue_id: inspectedIssueId })
          }
          state.setIsDirectReadOpen(true)
          break
        }
        case 'set-current-issue': {
          setIsSetCurrentIssueOpen(true)
          break
        }
        case 'move-front':
          // The useMoveToFront hook already invalidates the retained roll
          // bootstrap, and the bootstrap query is active here, so the mutation
          // settles with one authoritative refresh. An explicit `refetch()`
          // after the invalidation sent the bootstrap endpoint a second,
          // identical refresh (re-ran the in-flight session POST too).
          await moveToFrontMutation.mutate(selectedThread!.id)
          if (poolRefreshSettledErrored()) {
            setErrorMessage(`Moved ${selectedThread!.title}, but ${POOL_REFRESH_FAILED_REASON}`)
          }
          break
        case 'move-back':
          // Same single-refresh ownership as `move-front` above: the move hook
          // owns the queue-movement invalidation pass; no caller refresh.
          await moveToBackMutation.mutate(selectedThread!.id)
          if (poolRefreshSettledErrored()) {
            setErrorMessage(`Moved ${selectedThread!.title}, but ${POOL_REFRESH_FAILED_REASON}`)
          }
          break
        case 'snooze': {
          if (isSnoozed) {
            // The server endpoint removes the snooze (restoring the pending
            // roll and die when it is still the latest action) and the client
            // clears the browser cookie. The mutation refreshes die state. A
            // restored pending roll is seeded into the browser selection so
            // the Roll page can reopen it like any other offer (#6493).
            const restored = await unsnoozeMutation.mutate(selectedThread!.id)
            if (restored?.restored) pendingSelection?.seedFromOffer(restored)
            break
          }
          // The snooze endpoint acts on the session's pending thread, so the
          // action sheet may only snooze the series the reader rolled. Firing
          // the request for any other pooled series silently snoozed a
          // different series — or failed with a 400 that this handler used to
          // swallow into the console after the sheet had already closed, so the
          // click looked successful and nothing was recorded (#3260).
          if (!canSnoozeSeries({
            threadId: selectedThread!.id,
            isSnoozed,
            pendingThreadId: pendingSelection?.read()?.threadId ?? pendingSelection?.selection?.threadId ?? null,
          })) {
            setErrorMessage(SNOOZE_REQUIRES_PENDING_SERIES_REASON)
            break
          }
          // The id doubles as `expectedPendingThreadId`, which is what lets the
          // snooze hook recover an auth failure and reconcile an ambiguous one.
          // The mutation owns the single authoritative refresh; this handler
          // only reports its outcome so a stale pool is never silent.
          const outcome = await snoozeMutation.mutate(selectedThread!.id)
          // The snooze consumed the pending series: clear the browser
          // selection for that thread (#6493). A failed snooze throws above
          // and keeps the selection.
          pendingSelection?.clearForThread(selectedThread!.id)
          if (!outcome.refreshed) {
            if (onSnoozeRefreshFailed) {
              onSnoozeRefreshFailed(outcome.refreshError)
            } else {
              setErrorMessage(getApiErrorDetail(outcome.refreshError))
            }
          }
          break
        }
        case 'edit':
          navigate(`/thread/${selectedThread!.id}`, { state: { openEditModal: true } })
          break
      }
    } catch (error) {
      console.error('Action failed:', error)
      // The sheet already closed by this point, so a console-only failure left
      // the reader believing a no-op action had worked. Surface the reason
      // instead (#3260).
      setErrorMessage(getApiErrorDetail(error))
    }
  }

  async function handleSetDie(die: number) {
    // Die selection is render-derived from the scoped die-state query; the
    // `useSetDie` mutation invalidates that query (via
    // `invalidateAfterRollDieModeUpdate`), so the header picks up the new
    // die after the invalidated refetch without a bootstrap round-trip.
    try {
      await setDieMutation.mutate(die)
      return true
    } catch (error: unknown) {
      setErrorMessage(getApiErrorDetail(error))
      return false
    }
  }

  async function recoverPendingRollConflict() {
    // Steady state: the browser-owned selection is the pending source (#6493).
    const current = pendingSelection?.read() ?? pendingSelection?.selection ?? null
    if (current) {
      enterRatingView(current.threadId, current.result, ratingThreadFromPendingSelection(current))
      return true
    }
    // Ambiguous-response recovery only: refetch the scoped resources, then let
    // the newest roll event in die-state name the winner the lost offer chose.
    await refetchRollPool()
    const seeded = pendingSelection
      ? seedRollPendingSelectionFromLastRoll(queryClient, pendingSelection.userId)
      : null
    if (!seeded) return false
    enterRatingView(seeded.threadId, seeded.result, ratingThreadFromPendingSelection(seeded))
    return true
  }

  /**
   * Runs the confirmed whole-queue shuffle. The confirmation only closes once
   * the mutation succeeds, so a failure leaves the dialog in place and the
   * reader can retry without re-discovering the button. The reason renders
   * inside the dialog: a toast paints below the modal layer, and a native
   * `alert` blocks the page and is invisible to QA automation (issue #4193).
   */
  async function performShuffle() {
    try {
      // `useShuffleQueue` invalidates the retained roll bootstrap and the
      // query is active here, so the mutation settles with one authoritative
      // refresh; this handler must not issue a second one. A pool refresh
      // that failed inside that pass is reported here (no extra request) the
      // same way the snooze hook reports an exhausted refresh (#4276).
      await shuffleQueueMutation.mutate()
      if (poolRefreshSettledErrored()) {
        setShuffleError(`Shuffled, but ${POOL_REFRESH_FAILED_REASON}`)
        return
      }
      setShuffleError('')
      setIsShuffleOpen(false)
    } catch (error) {
      console.error('Shuffle failed:', error)
      setShuffleError(`Failed to shuffle pool: ${getApiErrorDetail(error)}`)
    }
  }

  // A native button disables after the first click re-renders, but two taps in
  // the same tick would otherwise start two roll intervals before that render.
  // The guard covers both the pending-offer shortcut and the timed roll path;
  // returning from Rate releases it (#5981).
  const rollGuardRef = useRef(false)

  // One token per commanded face. The renderer reports the exact token back
  // only after the commanded face is front-facing; the signal is reused by the
  // Rate handoff instead of inventing a second settle contract (#6046/#6031).
  const [spin, setSpin] = useState<DiceSpinCommand | null>(null)
  const spinTokenRef = useRef(0)
  const settleTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const announceTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const [landingAnnouncement, setLandingAnnouncement] = useState<RollLandingAnnouncement | null>(null)

  /**
   * The authoritative landing sequence of the in-flight offer (#6791/#6793).
   * `token` addresses the current step; `stepIndex` walks the commanded faces.
   * The guard stays held across the entire animation, so a second activation
   * can never issue another offer or interrupt the sequence.
   */
  interface PendingRollSequence {
    token: number
    steps: RollLandingStep[]
    stepIndex: number
    response: RollResponse
    snapshot: RollFaceSnapshot
  }
  const sequenceRef = useRef<PendingRollSequence | null>(null)

  function clearSettleTimeout() {
    if (settleTimeoutRef.current) {
      clearTimeout(settleTimeoutRef.current)
      settleTimeoutRef.current = null
    }
  }

  function clearAnnounceTimeout() {
    if (announceTimeoutRef.current) {
      clearTimeout(announceTimeoutRef.current)
      announceTimeoutRef.current = null
    }
  }

  function clearSequence() {
    sequenceRef.current = null
    clearSettleTimeout()
    clearAnnounceTimeout()
    setLandingAnnouncement(null)
  }

  // A rating view opened by another path (pending recovery, Rate, Roll Again)
  // supersedes any sequence still waiting for a renderer settle. Leaving Rate
  // does the same: an old offer must never reopen after its view was dismissed.
  useEffect(() => {
    const seq = sequenceRef.current
    if (seq != null && selectedThreadId != null && selectedThreadId !== seq.response.thread_id) {
      clearSequence()
      setIsRolling(false)
    }
  }, [selectedThreadId, setIsRolling])

  useEffect(() => {
    if (isRatingView) return
    rollGuardRef.current = false
    clearSequence()
    setIsRolling(false)
    // The offer is over once Rate closes (rate, snooze or cancel). Clearing the
    // spin lets the remounted die return to its idle showcase instead of
    // replaying the last settle and freezing on that face (#6177 follow-up).
    setSpin(null)
  }, [isRatingView, setIsRolling])

  /** Whether `token` addresses the sequence's final (resolving) step. */
  function isFinalLanding(token: number): boolean {
    const seq = sequenceRef.current
    return seq != null && seq.token === token && seq.stepIndex === seq.steps.length - 1
  }

  /**
   * Page-facing check: does this renderer settle resolve the offer? Only the
   * final landing opens the Rate presentation; intermediate action landings
   * are handled inside the hook (#6793).
   */
  function isResolvingSettle(token: number): boolean {
    return isFinalLanding(token)
  }

  /** Briefly announce an intermediate action landing on the lower third. */
  function announceLanding(step: RollLandingStep) {
    if (step.action) {
      const detailParts = [diceSpecialFaceTargetLabel(step.action), step.reason]
        .filter((part): part is string => Boolean(part))
      setLandingAnnouncement({
        face: step.face,
        kind: step.action.kind,
        label: diceSpecialFaceLabel(step.action),
        detail: detailParts.length > 0 ? detailParts.join(', ') : null,
      })
    } else {
      setLandingAnnouncement(null)
    }
  }

  /** Command the renderer to settle on `seq.steps[index]`, with its own clock. */
  function commandStep(seq: PendingRollSequence, index: number) {
    const step = seq.steps[index]
    if (!step) return
    seq.stepIndex = index
    const token = ++spinTokenRef.current
    seq.token = token
    clearSettleTimeout()
    const identity = getRollSettleIdentity(seq.snapshot, step.face)
    setSpin({
      face: step.face,
      // The resolving step carries the offer's final comic identity, so the
      // Rate handoff signal names the exact revealed comic even when the
      // resolving face is a ranked action face.
      issueId: step.isResolving ? (seq.response.issue_id ?? identity.issueId) : identity.issueId,
      threadId: step.isResolving ? (seq.response.thread_id ?? identity.threadId) : identity.threadId,
      identityLabel: identity.identityLabel,
      token,
    })
    if (reducedMotion) {
      // Reduced-motion readers reach the same authoritative sequence without
      // waiting for decorative frames (#6046).
      handleSettled(token, step.face)
    } else {
      settleTimeoutRef.current = setTimeout(
        () => handleSettled(token, step.face),
        ROLL_SETTLE_TIMEOUT_MS,
      )
    }
  }

  /**
   * Called once per commanded face by the renderer, and at most once per step
   * by the fallback clock. An intermediate landing is announced and followed
   * by the next commanded face; only the final (resolving) step reveals the
   * exact final comic in the rating view.
   */
  function handleSettled(token: number, face: number) {
    const seq = sequenceRef.current
    if (seq == null || seq.token !== token) return
    const step = seq.steps[seq.stepIndex]
    if (step == null) return
    clearSettleTimeout()

    if (!isFinalLanding(token)) {
      // Intermediate action landing: hold the face on the lower third, then
      // animate the next commanded face of the same frozen plan. No extra
      // offer call, snooze or die step happens here (#6791).
      setRolledResult(step.face)
      announceLanding(step)
      const nextIndex = seq.stepIndex + 1
      if (reducedMotion) {
        commandStep(seq, nextIndex)
        return
      }
      announceTimeoutRef.current = setTimeout(() => {
        announceTimeoutRef.current = null
        if (sequenceRef.current !== seq) return
        commandStep(seq, nextIndex)
      }, ROLL_ACTION_ANNOUNCE_MS)
      return
    }

    sequenceRef.current = null
    clearAnnounceTimeout()
    setLandingAnnouncement(null)
    setIsRolling(false)
    setRolledResult(face)
    void enterRatingView(seq.response.thread_id, seq.response.result, seq.response)
  }

  function handleRoll() {
    if (isRolling || rollGuardRef.current) return
    rollGuardRef.current = true
    navigator.vibrate?.(15)
    const pending = pendingSelection?.read() ?? pendingSelection?.selection ?? null
    if (pending && !suppressPendingAutoOpenRef.current) {
      enterRatingView(pending.threadId, pending.result, ratingThreadFromPendingSelection(pending))
      return
    }

    if (suppressPendingAutoOpenRef.current && pending) {
      suppressPendingAutoOpenRef.current = false
    }

    if (rollIntervalRef.current) clearInterval(rollIntervalRef.current)
    if (rollTimeoutRef.current) clearTimeout(rollTimeoutRef.current)
    clearSequence()
    // Snapshot before the command: pool refreshes and recovered offers must not
    // retarget the spin to a face that was not mapped when the offer was made.
    const snapshot = snapshotRollFaces(getFaceArt(), getDieSides())
    setSpin(null)
    setIsRolling(true)
    // Seeding the offer response below must not let the pending-session
    // hydration open Rate before the die settles (#6493/#6046): suppress the
    // auto-open for the duration of the spin. `enterRatingView` clears the
    // suppression when the settle opens Rate; failure paths clear it below.
    suppressPendingAutoOpenRef.current = true

    void (async () => {
      try {
        // One authoritative command per activation, issued immediately. Motion
        // never decides the winner and never delays state correctness.
        const response = await rollMutation.mutate()
        const sequence = resolveRollLandingSequence(snapshot, response)
        if (sequence == null || sequence.steps.length === 0) {
          rollGuardRef.current = false
          suppressPendingAutoOpenRef.current = false
          setIsRolling(false)
          setErrorMessage('The roll result could not be matched to a die face. Please roll again.')
          return
        }
        // Seed the browser-owned pending selection from the offer response
        // (#6493): this is now the restore source after a reload. Seeding
        // only after the sequence resolved keeps an unmappable response from
        // installing a selection the die tap would reopen instead of re-rolling.
        pendingSelection?.seedFromOffer(response)
        // The whole authoritative landing sequence is frozen here, at command
        // time, and played back step by step: every action landing is announced
        // and followed by the next commanded face without another offer call
        // (#6791/#6793).
        sequenceRef.current = {
          token: 0,
          steps: sequence.steps,
          stepIndex: 0,
          response,
          snapshot,
        }
        commandStep(sequenceRef.current, 0)
      } catch (error: unknown) {
        clearSequence()
        const status = getApiErrorStatus(error)
        const detail = getApiErrorDetail(error)
        if (status === 409 || isAmbiguousNetworkFailure(error)) {
          const recovered = await recoverPendingRollConflict()
          if (!recovered) {
            rollGuardRef.current = false
            suppressPendingAutoOpenRef.current = false
            setErrorMessage(
              detail || 'A roll is already pending. Rate, snooze, or cancel it before rolling again.',
            )
          }
          setIsRolling(false)
          return
        }
        console.error('Roll failed:', error)
        rollGuardRef.current = false
        suppressPendingAutoOpenRef.current = false
        setErrorMessage(detail || 'Failed to roll')
        setIsRolling(false)
      }
    })()
  }

  function handleKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault()
      handleRoll()
    }
  }

  useEffect(() => {
    return () => {
      if (rollIntervalRef.current) clearInterval(rollIntervalRef.current)
      if (rollTimeoutRef.current) clearTimeout(rollTimeoutRef.current)
      if (settleTimeoutRef.current) clearTimeout(settleTimeoutRef.current)
      if (announceTimeoutRef.current) clearTimeout(announceTimeoutRef.current)
    }
  }, [rollIntervalRef, rollTimeoutRef])

  return {
    handleThreadClick,
    handleShufflePool,
    performShuffle,
    handleAction,
    handleSetDie,
    recoverPendingRollConflict,
    handleRoll,
    handleKeyDown,
    spin,
    handleSettled,
    isResolvingSettle,
    landingAnnouncement,
  }
}