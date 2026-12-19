import { useCallback, useEffect, useRef, useState } from 'react'
import type { KeyboardEvent } from 'react'
import type { NavigateFunction } from 'react-router-dom'
import { queryClient } from '../../query/queryClient'
import { applyRecoveredRollOffer } from '../../query/rollCacheEffects'
import type { RollResponse } from '../../types'
import { getApiErrorDetail, getApiErrorStatus } from '../../utils/apiError'
import { isAmbiguousNetworkFailure } from '../../hooks/ambiguousNetworkFailure'
import {
  reconcileAmbiguousRollOffer,
  seedRollPendingSelectionFromLastRoll,
} from '../../hooks/rollMutationReconciliation'
import type { RollPendingSelectionController } from '../../state/rollPendingSelection'
import { useRollThreadActions, type RollMutations } from './useRollThreadActions'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'
import { ratingThreadFromPendingSelection } from './useRollPendingSession'
import type { ThreadMetadata } from './types'
import type { DiceFaceArt, DiceLaunchContext, DiceSpinCommand } from '../../components/diceTypes'
import { createDiceLaunchContext } from '../../components/diceThrowMotion'
import {
  diceSpecialFaceLabel,
  diceSpecialFaceTargetLabel,
  type DiceSpecialFaceKind,
} from '../../components/diceSpecialFaces'
import {
  getRollSettleIdentity,
  resolveCommittedRerollLanding,
  resolveRollLandingSequence,
  snapshotRollFaces,
  type RollFaceSnapshot,
  type RollLandingStep,
} from './rollSpin'

/**
 * Recovery-only upper bound so an unavailable renderer can never spin forever.
 * Normal motion settles inside the 500 ms launch envelope (a late response
 * finishes its bounded landing well under this watchdog), so a healthy
 * renderer reports its real final frame before Rate can open.
 */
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
 * Owns the retained roll orchestration: the timed dice roll, the
 * authoritative landing sequence playback, and the pending-conflict recovery
 * path. Thread actions delegate to `useRollThreadActions`. Mutations are
 * passed in from the page so this module never creates a second server-state
 * layer.
 */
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
    selectedThreadId,
    setErrorMessage,
    setIsRolling,
    setRolledResult,
    isRatingView,
  } = state
  const { rollMutation, rerollMutation } = mutations

  const { handleThreadClick, handleShufflePool, performShuffle, handleAction, handleSetDie } =
    useRollThreadActions({ state, pendingSelection, navigate, mutations, onSnoozeRefreshFailed })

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

  // A native button disables after the first click re-renders, but two taps in
  // the same tick would otherwise start two roll intervals before that render.
  // The guard covers both the pending-offer shortcut and the timed roll path;
  // returning from Rate releases it (#5981).
  const rollGuardRef = useRef(false)
  const rerollInFlightRef = useRef(false)
  const [rerollPresentation, setRerollPresentation] = useState<{
    faceArt: readonly DiceFaceArt[] | null
    sides: number
  } | null>(null)
  const clearRerollPresentation = useCallback(() => {
    rerollInFlightRef.current = false
    setRerollPresentation(null)
  }, [])

  // One token per commanded face. The renderer reports the exact token back
  // only after the commanded face is front-facing; the signal is reused by the
  // Rate handoff instead of inventing a second settle contract (#6046/#6031).
  const [spin, setSpin] = useState<DiceSpinCommand | null>(null)
  // Stable launch context for the current draw (#7234): created once when an
  // activation is accepted and reused across every commanded landing step.
  const [launch, setLaunch] = useState<DiceLaunchContext | null>(null)
  const launchRef = useRef<DiceLaunchContext | null>(null)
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

  const clearSettleTimeout = useCallback(() => {
    if (settleTimeoutRef.current) {
      clearTimeout(settleTimeoutRef.current)
      settleTimeoutRef.current = null
    }
  }, [])

  const clearAnnounceTimeout = useCallback(() => {
    if (announceTimeoutRef.current) {
      clearTimeout(announceTimeoutRef.current)
      announceTimeoutRef.current = null
    }
  }, [])

  const clearSequence = useCallback(() => {
    sequenceRef.current = null
    clearSettleTimeout()
    clearAnnounceTimeout()
    setLandingAnnouncement(null)
  }, [clearSettleTimeout, clearAnnounceTimeout])

  // A rating view opened by another path (pending recovery, Rate, Roll Again)
  // supersedes any sequence still waiting for a renderer settle. Leaving Rate
  // does the same: an old offer must never reopen after its view was dismissed.
  useEffect(() => {
    const seq = sequenceRef.current
    if (seq != null && selectedThreadId != null && selectedThreadId !== seq.response.thread_id) {
      clearSequence()
      clearRerollPresentation()
      setIsRolling(false)
      launchRef.current = null
      setLaunch(null)
    }
  }, [selectedThreadId, setIsRolling, clearSequence, clearRerollPresentation])

  useEffect(() => {
    // Roll Again closes Rate to remount the die, not to cancel the offer.
    if (isRatingView || rerollInFlightRef.current) return
    rollGuardRef.current = false
    clearSequence()
    setIsRolling(false)
    // The offer is over once Rate closes (rate, snooze or cancel). Clearing the
    // spin lets the remounted die return to its idle showcase instead of
    // replaying the last settle and freezing on that face (#6177 follow-up).
    setSpin(null)
    launchRef.current = null
    setLaunch(null)
  }, [isRatingView, setIsRolling, clearSequence])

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
      launch: launchRef.current,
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
    if (step == null || step.face !== face || announceTimeoutRef.current !== null) return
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
    clearRerollPresentation()
    setIsRolling(false)
    setRolledResult(face)
    void enterRatingView(seq.response.thread_id, seq.response.result, seq.response)
  }

  interface FailOfferOptions {
    /**
     * Keep the pending selection suppressed. Only an ambiguous/unverified
     * reroll needs this: the passed series may already have been snoozed, so
     * reopening it would resurrect a stale pick (#7387).
     */
    suppressPending?: boolean
    /**
     * Restore the still-pending rating view after a definite request failure.
     * The reroll was never committed, so the reader must be able to retry it
     * or submit the rating without a remount (#7387).
     */
    restorePending?: boolean
  }

  function failOffer(message: string, options: FailOfferOptions = {}) {
    const { suppressPending = false, restorePending = false } = options
    clearSequence()
    clearRerollPresentation()
    rollGuardRef.current = false
    suppressPendingAutoOpenRef.current = suppressPending
    setIsRolling(false)
    launchRef.current = null
    setLaunch(null)
    setSpin(null)
    setErrorMessage(message)
    if (restorePending) {
      const pending = pendingSelection?.read() ?? pendingSelection?.selection ?? null
      if (pending) {
        void enterRatingView(pending.threadId, pending.result, ratingThreadFromPendingSelection(pending))
        // enterRatingView clears the message for a fresh session. Keep the
        // failure detail in the restored view so the retry needs no remount.
        setErrorMessage(message)
      }
    }
  }

  async function recoverReroll(passedThreadId: number) {
    const outcome = await reconcileAmbiguousRollOffer(passedThreadId, queryClient, {
      onCommitted: () => applyRecoveredRollOffer(queryClient),
    })
    if (!outcome.committed) return false
    pendingSelection?.clearForThread(passedThreadId)
    const winner = pendingSelection
      ? seedRollPendingSelectionFromLastRoll(queryClient, pendingSelection.userId)
      : null
    if (!winner) return false
    await enterRatingView(winner.threadId, winner.result, ratingThreadFromPendingSelection(winner))
    return true
  }

  async function playOffer(launchContext?: DiceLaunchContext, passedThreadId?: number) {
    const isReroll = passedThreadId !== undefined
    if (rollIntervalRef.current) clearInterval(rollIntervalRef.current)
    if (rollTimeoutRef.current) clearTimeout(rollTimeoutRef.current)
    clearSequence()
    // A Roll Again steps the die on the server, so the mapping on screen when
    // the command starts cannot describe the winner it draws. Keep it only as
    // the plain-Roll presentation; the reroll snapshot is rebuilt from the
    // committed state after the response (#7387).
    const idlePresentation = { faceArt: getFaceArt(), sides: getDieSides() }
    const drawLaunch = launchContext ?? createDiceLaunchContext(0, 0)
    launchRef.current = drawLaunch
    setLaunch(drawLaunch)
    setSpin(null)
    setIsRolling(true)
    // The authoritative response, not hydration, may enter Rate after settle.
    suppressPendingAutoOpenRef.current = true
    if (isReroll) {
      rerollInFlightRef.current = true
      setRerollPresentation(idlePresentation)
      state.setSelectedThreadId(null)
      state.setActiveRatingThread(null)
      setRolledResult(null)
      state.setIsRatingView(false)
    }

    try {
      const response = passedThreadId === undefined
        ? await rollMutation.mutate()
        : await rerollMutation.mutate(passedThreadId)
      // The committed reroll write has already published the stepped die and
      // refreshed the scoped reads. Read the presentation now — never from the
      // pre-command mapping — so a winner on a newly exposed face still lands
      // on the committed die with the committed art (#7387). The response's own
      // die size is authoritative even if a refetch is slow.
      const presentation = isReroll
        ? { faceArt: getFaceArt(), sides: response.die_size }
        : idlePresentation
      if (isReroll) setRerollPresentation(presentation)
      const snapshot = snapshotRollFaces(presentation.faceArt, presentation.sides)
      const sequence = (isReroll
        ? resolveRollLandingSequence(snapshot, response)
            ?? resolveCommittedRerollLanding(snapshot, response)
        : resolveRollLandingSequence(snapshot, response))
      if (sequence == null || sequence.steps.length === 0) {
        // No face can honestly depict this offer. Never seed a pending
        // selection from an unpresentable response: it would reopen a Rating
        // view for a winner the die could not show. A committed reroll still
        // keeps the passed series suppressed (#7387).
        failOffer('The roll result could not be matched to a die face. Please roll again.', {
          suppressPending: isReroll,
        })
        return
      }
      pendingSelection?.seedFromOffer(response)
      // Play the same authoritative sequence for Roll and Roll Again. Each
      // landing uses the captured mapping and never makes another offer call.
      sequenceRef.current = { token: 0, steps: sequence.steps, stepIndex: 0, response, snapshot }
      commandStep(sequenceRef.current, 0)
    } catch (error: unknown) {
      const status = getApiErrorStatus(error)
      const detail = getApiErrorDetail(error)
      if (status === 409 || isAmbiguousNetworkFailure(error)) {
        try {
          const recovered = passedThreadId === undefined
            ? await recoverPendingRollConflict()
            : await recoverReroll(passedThreadId)
          if (recovered) {
            clearRerollPresentation()
            setIsRolling(false)
            launchRef.current = null
            setLaunch(null)
            return
          }
        } catch (recoveryError: unknown) {
          failOffer(getApiErrorDetail(recoveryError) || 'The roll could not be refreshed.', {
            suppressPending: isReroll,
          })
          return
        }
        const message = isReroll
          ? 'Roll Again may have committed, but its result could not be confirmed. Refresh before rolling again.'
          : 'A roll is already pending. Rate, snooze, or cancel it before rolling again.'
        failOffer(detail || message, { suppressPending: isReroll })
        return
      }
      console.error(isReroll ? 'Roll Again failed:' : 'Roll failed:', error)
      // A definite request failure never committed the reroll. Reopen the
      // retained pending rating view so the reader can retry or rate without
      // remounting; only ambiguous/unverified offers stay suppressed (#7387).
      failOffer(detail || (isReroll ? 'Failed to roll again' : 'Failed to roll'), {
        restorePending: isReroll,
      })
    }
  }

  function handleRoll(launchContext?: DiceLaunchContext) {
    if (isRolling || rollGuardRef.current) return
    rollGuardRef.current = true
    setErrorMessage('')
    navigator.vibrate?.(15)
    const pending = pendingSelection?.read() ?? pendingSelection?.selection ?? null
    if (pending && !suppressPendingAutoOpenRef.current) {
      void enterRatingView(pending.threadId, pending.result, ratingThreadFromPendingSelection(pending))
      return
    }
    void playOffer(launchContext)
  }

  async function handleReroll(): Promise<void> {
    if (!isRatingView || isRolling || rerollInFlightRef.current) return
    const passedThreadId = state.activeRatingThread?.id ?? pendingSelection?.read()?.threadId
    if (passedThreadId == null) return
    rollGuardRef.current = true
    setErrorMessage('')
    navigator.vibrate?.(15)
    await playOffer(undefined, passedThreadId)
  }

  function handleKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault()
      if (isRolling || rollGuardRef.current) return
      handleRoll(createDiceLaunchContext(0, 0))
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
    handleReroll,
    handleKeyDown,
    rerollPresentation,
    spin,
    launch,
    handleSettled,
    isResolvingSettle,
    landingAnnouncement,
  }
}