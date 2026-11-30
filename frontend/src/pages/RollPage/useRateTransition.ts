import { useCallback, useEffect, useRef, useState } from 'react'
import type { DiceFaceArt } from '../../components/diceTypes'
import type { CoverFlightState } from './components/CoverFlight'
import {
  coverUrlForSettledFace,
  faceForSettledIdentity,
  readDieRect,
  readRateRect,
  type SettledFaceIdentity,
  type TransitionPoolEntry,
  type TransitionRect,
} from './rateTransition'

/** Presentation-only pause after a real settle, never a substitute for it. */
export const SETTLED_PRESENTATION_MS = 180
/** Bounded fade when the exact face is absent from the refreshed pool. */
export const REVERSE_FALLBACK_MS = 320

export type RateTransitionStage = 'idle' | 'settled' | 'expanding' | 'rating' | 'reversing'

interface UseRateTransitionParams {
  reducedMotion: boolean
  isRatingView: boolean
  pool: readonly TransitionPoolEntry[]
  faceArt: readonly DiceFaceArt[]
  /** Called only after the renderer has reported the exact settled face. */
  onSettledEnter: (token: number, face: number) => void
}

interface PendingSettle {
  token: number
  face: number
}

interface ExitIntent {
  identity: SettledFaceIdentity
  rect: TransitionRect
  url: string
}

/**
 * Presentation-only bridge between the renderer's authoritative settle signal
 * and the canonical Rate workspace (#6031). It never selects an issue, issues
 * a command, or delays a mutation: `onSettledEnter` is invoked only after the
 * renderer reports the exact face, and exit animations run after the domain
 * mutation has committed and Rate has closed.
 */
export function useRateTransition({
  reducedMotion,
  isRatingView,
  pool,
  faceArt,
  onSettledEnter,
}: UseRateTransitionParams) {
  const [stage, setStage] = useState<RateTransitionStage>('idle')
  const [flight, setFlight] = useState<CoverFlightState | null>(null)
  const [reverseFlight, setReverseFlight] = useState<CoverFlightState | null>(null)
  const [reverseTargetFace, setReverseTargetFace] = useState<number | null>(null)
  const [reverseTargetRect, setReverseTargetRect] = useState<TransitionRect | null>(null)

  const paramsRef = useRef({ reducedMotion, pool, faceArt, onSettledEnter })
  paramsRef.current = { reducedMotion, pool, faceArt, onSettledEnter }
  const pendingRef = useRef<PendingSettle | null>(null)
  const exitRef = useRef<ExitIntent | null>(null)
  const forwardUrlRef = useRef<string | null>(null)
  const forwardRectRef = useRef<TransitionRect | null>(null)
  const wasRatingRef = useRef(isRatingView)
  const timersRef = useRef<number[]>([])
  const framesRef = useRef<number[]>([])

  const clearScheduled = useCallback(() => {
    for (const timer of timersRef.current) window.clearTimeout(timer)
    for (const frame of framesRef.current) window.cancelAnimationFrame(frame)
    timersRef.current = []
    framesRef.current = []
  }, [])

  const reset = useCallback(() => {
    clearScheduled()
    pendingRef.current = null
    exitRef.current = null
    forwardUrlRef.current = null
    setStage('idle')
    setFlight(null)
    setReverseFlight(null)
    setReverseTargetFace(null)
    setReverseTargetRect(null)
  }, [clearScheduled])

  /** Start the brief upright-face presentation after a genuine renderer settle. */
  const beginSettledPresentation = useCallback((
    token: number,
    face: number,
    _identity: SettledFaceIdentity,
  ) => {
    if (pendingRef.current?.token === token) return
    pendingRef.current = { token, face }
    clearScheduled()

    const { reducedMotion: skipMotion, faceArt: art, onSettledEnter: enter } = paramsRef.current
    const rect = skipMotion ? null : readDieRect()
    const url = skipMotion ? null : coverUrlForSettledFace(art, face)
    if (!rect || !url) {
      // Missing art, hidden die or reduced motion still reaches the exact Rate
      // result; only the decorative expansion is skipped.
      enter(token, face)
      setStage('rating')
      return
    }

    forwardUrlRef.current = url
    forwardRectRef.current = rect
    setFlight({ url, rect })
    setStage('settled')
    timersRef.current.push(window.setTimeout(() => {
      setStage('expanding')
      paramsRef.current.onSettledEnter(token, face)
    }, SETTLED_PRESENTATION_MS))
  }, [clearScheduled])

  /** Remember the Rate artwork bounds before an exit mutation changes the DOM. */
  const noteRatingExit = useCallback((identity: SettledFaceIdentity) => {
    // A Rate view without artwork still has a workspace; reuse the captured
    // source geometry so the reverse/fade path is never skipped (missing art).
    const rect = readRateRect() ?? forwardRectRef.current
    const url = forwardUrlRef.current
    if (!rect || !url) {
      exitRef.current = null
      return
    }
    exitRef.current = { identity, rect, url }
  }, [])

  const finishFlight = useCallback(() => {
    setFlight(null)
    setStage((current) => (current === 'expanding' ? 'rating' : current))
  }, [])

  useEffect(() => {
    const wasRating = wasRatingRef.current
    wasRatingRef.current = isRatingView
    if (!wasRating || isRatingView) return

    const exit = exitRef.current
    exitRef.current = null
    if (!exit || paramsRef.current.reducedMotion) {
      reset()
      return
    }

    // The pool used here is the freshly committed one, never the cached pool
    // that produced the original offer. A removed face gets a clean fade.
    const face = faceForSettledIdentity(paramsRef.current.pool, exit.identity)
    if (face == null) {
      setStage('reversing')
      timersRef.current.push(window.setTimeout(reset, REVERSE_FALLBACK_MS))
      return
    }

    setReverseTargetFace(face)
    setStage('reversing')
    framesRef.current.push(window.requestAnimationFrame(() => {
      const target = readDieRect()
      if (!target) {
        timersRef.current.push(window.setTimeout(reset, REVERSE_FALLBACK_MS))
        return
      }
      setReverseTargetRect(target)
      setReverseFlight({ url: exit.url, rect: exit.rect, targetRect: target })
    }))
  }, [isRatingView, reset])

  useEffect(() => {
    if (stage === 'idle') return
    const onResize = () => reset()
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [stage, reset])

  useEffect(() => clearScheduled, [clearScheduled])

  return {
    stage,
    flight,
    reverseFlight,
    reverseTargetFace,
    reverseTargetRect,
    beginSettledPresentation,
    noteRatingExit,
    finishFlight,
    finishReverse: reset,
  }
}
