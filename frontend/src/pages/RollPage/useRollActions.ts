import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { getApiErrorDetail, getApiErrorStatus } from '../../utils/apiError'
import { isAmbiguousNetworkFailure } from '../../hooks/ambiguousNetworkFailure'
import { useRollThreadActions } from './useRollThreadActions'
import { ratingThreadFromPendingSelection } from './useRollPendingSession'
import { recoverCommittedReroll, recoverPendingRollOffer } from './rollOfferRecovery'
import type { UseRollActionsParams } from './rollActionTypes'
import { useUnseenLanding } from './useUnseenLanding'
import type { DiceFaceArt, DiceLaunchContext, DiceSpinCommand } from '../../components/diceTypes'
import { createDiceLaunchContext } from '../../components/diceThrowMotion'
import { diceSpecialFaceLabel, diceSpecialFaceTargetLabel } from '../../components/diceSpecialFaces'
import {
  getRollSettleIdentity, passedComicLabel,
  resolveRerollLanding,
  resolveRollLandingSequence,
  snapshotRollFaces,
  withoutSnoozedSeries,
  type RollLandingStep,
} from './rollSpin'
import {
  ROLL_ACTION_ANNOUNCE_MS,
  ROLL_SETTLE_TIMEOUT_MS,
  type PendingRollSequence,
  type RollLandingAnnouncement,
} from './rollLandingTypes'

import { chooseSelectionAnimation, isDieSelectionAnimation, type SelectionAnimationChoice } from './selectionAnimations'

export { ROLL_ACTION_ANNOUNCE_MS, ROLL_SETTLE_TIMEOUT_MS, type RollLandingAnnouncement } from './rollLandingTypes'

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
  onSeriesSnoozed,
  getFaceArt = () => null,
  getDieSides = () => 6,
  getPoolSize,
  getSelectionAnimationPreference,
  getSelectionAnimationUnlock,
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
  const refreshPool = rollMutation.refreshPoolAfterResult
  const { handleThreadClick, handleShufflePool, performShuffle, handleAction, handleSetDie } =
    useRollThreadActions({ state, pendingSelection, navigate, mutations, onSnoozeRefreshFailed })

  const recoverPendingRollConflict = () =>
    recoverPendingRollOffer({ pendingSelection, enterRatingView }, refetchRollPool)

  // A native button disables after the first click re-renders, but two taps in
  // the same tick would otherwise start two roll intervals before that render.
  // The guard covers both the pending-offer shortcut and the timed roll path;
  // returning from Rate releases it (#5981).
  const rollGuardRef = useRef(false)
  const rerollInFlightRef = useRef(false)
  // Only the newest request may land: a retry replaces a late one (#7522).
  const attemptRef = useRef<{ passedThreadId?: number } | null>(null)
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

  const sequenceRef = useRef<(PendingRollSequence & { passedComic: string }) | null>(null)
  const [selectionAnimation, setSelectionAnimation] = useState<SelectionAnimationChoice | null>(null)
  const nonDieRevealRef = useRef<{ token: number; response: PendingRollSequence['response']; passedComic: string } | null>(null)
  const nonDieRevealTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null)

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
  const clearNonDieReveal = useCallback(() => {
    if (nonDieRevealTimeoutRef.current) {
      clearTimeout(nonDieRevealTimeoutRef.current)
      nonDieRevealTimeoutRef.current = null
    }
    // A committed non-die reveal dropped before its handoff still reads the pool once (#7511).
    if (nonDieRevealRef.current != null) refreshPool?.()
    nonDieRevealRef.current = null
  }, [refreshPool])
  const clearSequence = useCallback(() => {
    // A committed landing dropped before its reveal still reads the pool once (#7511).
    if (sequenceRef.current != null) refreshPool?.()
    sequenceRef.current = null
    clearNonDieReveal()
    clearSettleTimeout()
    clearAnnounceTimeout()
    setLandingAnnouncement(null)
  }, [clearSettleTimeout, clearAnnounceTimeout, clearNonDieReveal, refreshPool])

  // A rating view opened by another path (pending recovery, Rate, Roll Again)
  // supersedes any sequence still waiting for a renderer settle. Leaving Rate
  // does the same: an old offer must never reopen after its view was dismissed.
  useEffect(() => {
    const seq = sequenceRef.current
    const nonDie = nonDieRevealRef.current
    // Roll Again deliberately keeps the previous rating selection mounted
    // while its new offer is animating above it. The response has a different
    // thread id by design, so the normal stale-sequence guard must not cancel
    // this in-flight reroll (#7435).
    if (rerollInFlightRef.current) return
    const staleDie = seq != null && selectedThreadId != null && selectedThreadId !== seq.response.thread_id
    const staleNonDie = nonDie != null && selectedThreadId != null && selectedThreadId !== nonDie.response.thread_id
    if (staleDie || staleNonDie) {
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
      identityLabel: step.isResolving ? (step.identityLabel ?? identity.identityLabel) : identity.identityLabel,
      token,
      launch: launchRef.current,
    })
    if (reducedMotion && !step.isResolving) {
      // Reduced-motion readers advance intermediate action landings without
      // waiting for decorative frames (#6046). The resolving step still waits
      // for the renderer settle (or the watchdog) so the readable pause before
      // Rate runs for them too (#7388).
      handleSettled(token, step.face)
    } else {
      settleTimeoutRef.current = setTimeout(
        () => handleSettled(token, step.face),
        ROLL_SETTLE_TIMEOUT_MS,
      )
    }
  }

  /**
   * The renderer reported the final face: stop the rolling UI now so the die
   * reads as settled (not "Rolling…") during the brief readable pause before
   * the pick is revealed (#7388).
   */
  function acknowledgeResolvedSettle(token: number, face: number): boolean {
    const seq = sequenceRef.current
    if (seq == null || seq.token !== token) return false
    const step = seq.steps[seq.stepIndex]
    if (step == null || step.face !== face || announceTimeoutRef.current !== null) return false
    if (!isFinalLanding(token)) return false
    clearSettleTimeout()
    setIsRolling(false)
    setRolledResult(face)
    return true
  }

  /** Open the pick for a final landing that was already acknowledged. */
  function revealResolvedSettle(token: number, face: number) {
    const seq = sequenceRef.current
    if (seq == null || seq.token !== token) return
    if (!isFinalLanding(token)) return
    // The reveal is only valid for the settle that was acknowledged: a stale
    // token, a different face or a superseded sequence must never open Rate.
    if (!acknowledgeResolvedSettle(token, face)) return
    sequenceRef.current = null
    clearAnnounceTimeout()
    setLandingAnnouncement(null)
    // The resolved reroll pick is on screen now: drop the reroll presentation
    // so the next mount reads the committed die (#7387).
    clearRerollPresentation()
    void enterRatingView(seq.response.thread_id, seq.response.result, seq.response)
    if (seq.response.snoozed_thread_id != null) onSeriesSnoozed?.(seq.response.snoozed_thread_id, seq.passedComic)
    requestAnimationFrame(() => refreshPool?.()) // One pool read once the result renders (#7511).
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

    revealResolvedSettle(token, face)
  }

  function failOffer(message: string, options: { suppressPending?: boolean; restorePending?: boolean } = {}) {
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
        setErrorMessage(message) // enterRatingView clears it; keep the failure visible.
      }
    }
  }

  const recoverReroll = (passedThreadId: number) =>
    recoverCommittedReroll({ pendingSelection, enterRatingView }, passedThreadId)

  async function playOffer(launchContext?: DiceLaunchContext, passedThreadId?: number) {
    const isReroll = passedThreadId !== undefined
    const attempt = { passedThreadId }
    attemptRef.current = attempt
    if (rollIntervalRef.current) clearInterval(rollIntervalRef.current)
    if (rollTimeoutRef.current) clearTimeout(rollTimeoutRef.current)
    clearSequence()
    // Reroll steps the die; only a plain Roll uses the pre-command mapping (#7387).
    const idlePresentation = { faceArt: getFaceArt(), sides: getDieSides() }
    const passedComic = passedComicLabel(idlePresentation.faceArt, passedThreadId, state.activeRatingThread)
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
      // Keep Rate mounted while Roll Again runs. The die is rendered as a
      // presentation layer over the current comic, so closing the workspace
      // first cannot expose an empty/reflowed Roll stage (#7435).
    }

    try {
      const response = passedThreadId === undefined
        ? await rollMutation.mutate()
        : await rerollMutation.mutate(passedThreadId)
      if (attemptRef.current !== attempt) return

      const poolSize = getPoolSize?.() ?? getDieSides()
      const choice = chooseSelectionAnimation({
        poolSize,
        preference: getSelectionAnimationPreference?.() ?? 'auto',
        unlock: getSelectionAnimationUnlock?.() ?? null,
      })
      setSelectionAnimation(choice)

      // Non-die selection animations play the pre-decided server result without
      // waiting on the network (the response is already in hand). The die path
      // remains the signature/default for die-matching pools and rerolls.
      if (!isReroll && !isDieSelectionAnimation(choice)) {
        pendingSelection?.seedFromOffer(response)
        nonDieRevealRef.current = { token: ++spinTokenRef.current, response, passedComic }
        setRolledResult(response.result ?? null)
        // A non-die animation owns playback; no die launch/spin is commanded.
        launchRef.current = null
        setLaunch(null)
        setSpin(null)
        // Reveal after a short, non-network pause; reduced motion reveals immediately.
        const revealDelayMs = reducedMotion ? 0 : 900
        if (revealDelayMs === 0) {
          const pending = nonDieRevealRef.current
          if (pending) {
            nonDieRevealRef.current = null
            setIsRolling(false)
            void enterRatingView(pending.response.thread_id, pending.response.result, pending.response)
            if (pending.response.snoozed_thread_id != null) onSeriesSnoozed?.(pending.response.snoozed_thread_id, pending.passedComic)
            requestAnimationFrame(() => refreshPool?.())
          }
        } else {
          const token = nonDieRevealRef.current.token
          nonDieRevealTimeoutRef.current = setTimeout(() => {
            const pending = nonDieRevealRef.current
            if (pending == null || pending.token !== token) return
            nonDieRevealRef.current = null
            nonDieRevealTimeoutRef.current = null
            setIsRolling(false)
            void enterRatingView(pending.response.thread_id, pending.response.result, pending.response)
            if (pending.response.snoozed_thread_id != null) onSeriesSnoozed?.(pending.response.snoozed_thread_id, pending.passedComic)
            requestAnimationFrame(() => refreshPool?.())
          }, revealDelayMs)
        }
        return
      }

      // Rebuild from the committed die, never the old mapping (#7387).
      const presentation = isReroll
        ? { faceArt: withoutSnoozedSeries(getFaceArt(), response.snoozed_thread_id), sides: response.die_size }
        : idlePresentation
      let snapshot = snapshotRollFaces(presentation.faceArt, presentation.sides)
      if (!isReroll && snapshot.faces.every(face => face.state === 'unused')) {
        // A tappable loading die has no identities to freeze (#7749).
        snapshot = snapshotRollFaces(getFaceArt(), getDieSides())
        if (snapshot.faces.every(face => face.state === 'unused') && response.thread_id > 0 && response.issue_id != null) {
          pendingSelection?.seedFromOffer(response)
          setIsRolling(false)
          launchRef.current = null
          setLaunch(null)
          void enterRatingView(response.thread_id, response.result, response)
          requestAnimationFrame(() => refreshPool?.())
          return
        }
      }
      const { sequence, ...landing } = isReroll
        ? resolveRerollLanding(presentation, snapshot, response)
        : { presentation, snapshot, sequence: resolveRollLandingSequence(snapshot, response) }
      if (isReroll) setRerollPresentation(landing.presentation)
      snapshot = landing.snapshot
      if (sequence == null || sequence.steps.length === 0) {
        // Never seed pending from an unpresentable response (#7387).
        failOffer('The roll result could not be matched to a die face. Please roll again.', {
          suppressPending: isReroll,
        })
        refreshPool?.()
        return
      }
      pendingSelection?.seedFromOffer(response)
      // Play the same authoritative sequence for Roll and Roll Again. Each
      // landing uses the captured mapping and never makes another offer call.
      sequenceRef.current = { token: 0, steps: sequence.steps, stepIndex: 0, response, snapshot, passedComic }
      commandStep(sequenceRef.current, 0)
    } catch (error: unknown) {
      if (attemptRef.current !== attempt) return
      const status = getApiErrorStatus(error)
      // Without a status the detail is a raw network message, never for readers.
      const detail = status == null ? null : getApiErrorDetail(error)
      const lost = 'That roll did not go through. Tap the die to try again.'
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
          : status == null ? lost : 'A roll is already pending. Rate, snooze, or cancel it before rolling again.'
        failOffer(detail || message, { suppressPending: isReroll })
        return
      }
      console.error(isReroll ? 'Roll Again failed:' : 'Roll failed:', error)
      // Definite failure: restore Rate for retry; unverified stays suppressed (#7387).
      failOffer(detail || (isReroll ? 'Failed to roll again' : lost), {
        restorePending: isReroll,
      })
    }
  }

  /** Throw the die onto an offer that is already known. */
  function landKnownOffer(response: PendingRollSequence['response']): boolean {
    const snapshot = snapshotRollFaces(getFaceArt(), getDieSides())
    const sequence = resolveRollLandingSequence(snapshot, response)
    if (!sequence?.steps.length) return false
    rollGuardRef.current = suppressPendingAutoOpenRef.current = true
    launchRef.current = createDiceLaunchContext(0, 0)
    setLaunch(launchRef.current)
    setIsRolling(true)
    const known = { token: 0, steps: sequence.steps, stepIndex: 0, response, snapshot, passedComic: '' }
    sequenceRef.current = known
    commandStep(known, 0)
    return true
  }

  useUnseenLanding({ pendingSelection, busyRef: suppressPendingAutoOpenRef, isRatingView, sides: getDieSides, land: landKnownOffer })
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

  async function handleReroll(passedThreadId?: number): Promise<void> {
    if (!isRatingView || isRolling || rerollInFlightRef.current) return
    const expectedThreadId = passedThreadId ?? state.activeRatingThread?.id ?? pendingSelection?.read()?.threadId
    if (expectedThreadId == null) return
    rollGuardRef.current = true
    setErrorMessage('')
    navigator.vibrate?.(15)
    await playOffer(undefined, expectedThreadId)
  }

  /** Ask again for a very late answer. The offer key is reused, so it can never roll twice. */
  function retryLateRoll() {
    if (!isRolling || sequenceRef.current != null || attemptRef.current == null) return
    void playOffer(createDiceLaunchContext(0, 0), attemptRef.current.passedThreadId)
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
      if (nonDieRevealTimeoutRef.current) clearTimeout(nonDieRevealTimeoutRef.current)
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
    retryLateRoll,
    handleKeyDown,
    rerollPresentation,
    spin,
    launch,
    handleSettled,
    acknowledgeResolvedSettle,
    revealResolvedSettle,
    isResolvingSettle,
    landingAnnouncement,
    selectionAnimation,
  }
}
