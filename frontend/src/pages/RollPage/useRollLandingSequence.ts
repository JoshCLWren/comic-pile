import { useCallback, useRef, useState } from 'react'
import type { DiceLaunchContext, DiceSpinCommand } from '../../components/diceTypes'
import type { ThreadMetadata } from './types'
import { getRollSettleIdentity, type RollLandingStep } from './rollSpin'
import {
  buildLandingAnnouncement,
  ROLL_ACTION_ANNOUNCE_MS,
  ROLL_SETTLE_TIMEOUT_MS,
  type PendingRollSequence,
  type RollLandingAnnouncement,
} from './rollLandingTypes'

/** Everything `useRollActions` contributes to the landing-sequence clock. */
export interface RollLandingSequenceDeps {
  setIsRolling: (value: boolean) => void
  setRolledResult: (value: number | null) => void
  rollGuardRef: { current: boolean }
  clearNonDieReveal: () => void
  clearRerollPresentation: () => void
  enterRatingView: (
    threadId: number | null,
    result?: number | null,
    metadata?: ThreadMetadata | null,
  ) => Promise<void>
  onSeriesSnoozed?: (threadId: number, comic: string) => void
  refreshPool: (() => void) | undefined
  reducedMotion: boolean
}

/**
 * Owns the authoritative landing-sequence playback: the per-step settle
 * clock, the lower-third announcements, and the resolving-step reveal into
 * the rating view. `useRollActions` commands steps and reads the settle
 * signals; the token/ref plumbing stays here so only this module walks the
 * frozen plan (#6791/#6793).
 */
export function useRollLandingSequence({
  setIsRolling,
  setRolledResult,
  rollGuardRef,
  clearNonDieReveal,
  clearRerollPresentation,
  enterRatingView,
  onSeriesSnoozed,
  refreshPool,
  reducedMotion,
}: RollLandingSequenceDeps) {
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

  const clearSettleTimeout = useCallback(() => {
    if (settleTimeoutRef.current) { clearTimeout(settleTimeoutRef.current); settleTimeoutRef.current = null }
  }, [])
  const clearAnnounceTimeout = useCallback(() => {
    if (announceTimeoutRef.current) { clearTimeout(announceTimeoutRef.current); announceTimeoutRef.current = null }
  }, [])
  const clearSequence = useCallback(() => {
    // A committed landing dropped before its reveal still reads the pool once (#7511).
    if (sequenceRef.current != null) refreshPool?.()
    sequenceRef.current = null
    clearNonDieReveal()
    clearSettleTimeout()
    clearAnnounceTimeout()
    setLandingAnnouncement(null)
  }, [clearSettleTimeout, clearAnnounceTimeout, clearNonDieReveal, refreshPool])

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
    setLandingAnnouncement(buildLandingAnnouncement(step))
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
    rollGuardRef.current = false
    void enterRatingView(seq.response.thread_id, seq.response.result, seq.response)
    if (seq.response.snoozed_thread_id != null) onSeriesSnoozed?.(seq.response.snoozed_thread_id, seq.passedComic)
    requestAnimationFrame(() => refreshPool?.()) // One pool read once the result renders (#7511).
  }

  /**
   * Called once per commanded face by the renderer, and at most once per step
   * by the fallback clock. An intermediate landing is announced and followed
   * by the next commanded face of the same frozen plan; only the final
   * (resolving) step reveals the exact final comic in the rating view.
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

  return {
    spin,
    setSpin,
    launch,
    setLaunch,
    launchRef,
    landingAnnouncement,
    sequenceRef,
    spinTokenRef,
    settleTimeoutRef,
    announceTimeoutRef,
    clearSequence,
    clearSettleTimeout,
    clearAnnounceTimeout,
    isResolvingSettle,
    commandStep,
    handleSettled,
    acknowledgeResolvedSettle,
    revealResolvedSettle,
  }
}
