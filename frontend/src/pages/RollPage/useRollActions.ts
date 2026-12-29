import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { getApiErrorDetail, getApiErrorStatus } from '../../utils/apiError'
import { isAmbiguousNetworkFailure } from '../../hooks/ambiguousNetworkFailure'
import { useRollThreadActions } from './useRollThreadActions'
import { ratingThreadFromPendingSelection } from './useRollPendingSession'
import { recoverCommittedReroll, recoverPendingRollOffer } from './rollOfferRecovery'
import type { UseRollActionsParams } from './rollActionTypes'
import { useUnseenLanding } from './useUnseenLanding'
import type { DiceFaceArt, DiceLaunchContext } from '../../components/diceTypes'
import { createDiceLaunchContext } from '../../components/diceThrowMotion'
import {
  passedComicLabel,
  resolveRerollLanding,
  resolveRollLandingSequence,
  snapshotRollFaces,
  withoutSnoozedSeries,
} from './rollSpin'
import { type PendingRollSequence } from './rollLandingTypes'

import { chooseSelectionAnimation, isDieSelectionAnimation } from './selectionAnimations'
import { useSelectionAnimationPlayback } from './selectionAnimations/useSelectionAnimationPlayback'
import { useRollLandingSequence } from './useRollLandingSequence'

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

  const { selectionAnimation, setSelectionAnimation, selectionAnimationWinner, setSelectionAnimationWinner, revealRef: nonDieRevealRef, timeoutRef: nonDieRevealTimeoutRef, clearNonDieReveal } = useSelectionAnimationPlayback(refreshPool)

  // The landing-sequence clock owns the per-step settle timing, the lower-third
  // announcements and the resolving reveal; this module commands its steps and
  // reads the settle signals (#6791/#6793).
  const {
    spin, setSpin, launch, setLaunch, launchRef, landingAnnouncement,
    sequenceRef, spinTokenRef, settleTimeoutRef, announceTimeoutRef,
    clearSequence,
    commandStep, handleSettled, acknowledgeResolvedSettle, revealResolvedSettle, isResolvingSettle,
  } = useRollLandingSequence({
    setIsRolling,
    setRolledResult,
    rollGuardRef,
    clearNonDieReveal,
    clearRerollPresentation,
    enterRatingView,
    onSeriesSnoozed,
    refreshPool,
    reducedMotion,
  })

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
    const stale = (seq != null && selectedThreadId != null && selectedThreadId !== seq.response.thread_id)
      || (nonDie != null && selectedThreadId != null && selectedThreadId !== nonDie.response.thread_id)
    if (stale) {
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

  function failOffer(message: string, options: { suppressPending?: boolean; restorePending?: boolean } = {}) {
    const { suppressPending = false, restorePending = false } = options
    clearSequence(); clearRerollPresentation(); rollGuardRef.current = false
    suppressPendingAutoOpenRef.current = suppressPending; setIsRolling(false)
    launchRef.current = null; setLaunch(null); setSpin(null); setErrorMessage(message)
    if (restorePending) {
      const pending = pendingSelection?.read() ?? pendingSelection?.selection ?? null
      if (pending) { void enterRatingView(pending.threadId, pending.result, ratingThreadFromPendingSelection(pending)); setErrorMessage(message) }
    }
  }

  const recoverPendingRollConflict = () =>
    recoverPendingRollOffer({ pendingSelection, enterRatingView }, refetchRollPool)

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

      const choice = isReroll
        ? ({ id: 'die', reason: 'die-matching-pool' } as const)
        : chooseSelectionAnimation({ poolSize: getPoolSize?.() ?? getDieSides(), preference: getSelectionAnimationPreference?.() ?? 'auto', unlock: getSelectionAnimationUnlock?.() ?? null })

      // Non-die animations play the pre-decided server result (response is already in hand).
      if (!isReroll && !isDieSelectionAnimation(choice)) {
        setSelectionAnimation(choice)
        setSelectionAnimationWinner({
          threadId: response.thread_id,
          issueId: response.issue_id ?? null,
          title: response.title ?? 'Selected issue',
          issueNumber: response.issue_number ?? null,
        })
        pendingSelection?.seedFromOffer(response)
        const pending = { token: ++spinTokenRef.current, response, passedComic }
        nonDieRevealRef.current = pending; setRolledResult(response.result ?? null)
        launchRef.current = null; setLaunch(null); setSpin(null)
        const reveal = () => {
          if (nonDieRevealRef.current?.token !== pending.token) return
          nonDieRevealRef.current = null; nonDieRevealTimeoutRef.current = null; rollGuardRef.current = false; setIsRolling(false)
          void enterRatingView(pending.response.thread_id, pending.response.result, pending.response)
          if (pending.response.snoozed_thread_id != null) onSeriesSnoozed?.(pending.response.snoozed_thread_id, pending.passedComic)
          requestAnimationFrame(() => refreshPool?.())
        }
        // Reduced motion: keep the static result visible for a short settle so it
        // is observable before the rating view takes over (#8123). The wheel needs
        // a longer spin in normal motion to land on the pre-decided segment.
        const revealMs = reducedMotion ? 150 : (choice.id === 'wheel' ? 1800 : 900)
        nonDieRevealTimeoutRef.current = setTimeout(reveal, revealMs)
        return
      }
      setSelectionAnimation(choice)
      setSelectionAnimationWinner(null)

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
          rollGuardRef.current = false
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
      const detail = status == null ? null : getApiErrorDetail(error)
      const lost = 'That roll did not go through. Tap the die to try again.'
      if (status === 409 || isAmbiguousNetworkFailure(error)) {
        try {
          const recovered = passedThreadId === undefined ? await recoverPendingRollOffer({ pendingSelection, enterRatingView }, refetchRollPool) : await recoverReroll(passedThreadId)
          if (recovered) { clearRerollPresentation(); setIsRolling(false); launchRef.current = null; setLaunch(null); return }
        } catch (recoveryError: unknown) {
          failOffer(getApiErrorDetail(recoveryError) || 'The roll could not be refreshed.', { suppressPending: isReroll }); return
        }
        const message = isReroll ? 'Roll Again may have committed, but its result could not be confirmed. Refresh before rolling again.' : status == null ? lost : 'A roll is already pending. Rate, snooze, or cancel it before rolling again.'
        failOffer(detail || message, { suppressPending: isReroll }); return
      }
      console.error(isReroll ? 'Roll Again failed:' : 'Roll failed:', error)
      failOffer(detail || (isReroll ? 'Failed to roll again' : lost), { restorePending: isReroll })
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
    if (isRolling || isRatingView || rollGuardRef.current) return
    rollGuardRef.current = true; setErrorMessage(''); navigator.vibrate?.(15)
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
    rollGuardRef.current = true; setErrorMessage(''); navigator.vibrate?.(15)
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
      if (isRolling || isRatingView || rollGuardRef.current) return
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
    selectionAnimationWinner,
  }
}
